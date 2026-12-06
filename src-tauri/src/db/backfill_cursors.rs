//! Byte cursors for the idempotent startup backfills.
//!
//! Each backfill records how far it has read in each `Chat-*.log`. Later
//! launches read only the tail, with a fixed lookback so a stateful per-file
//! tracker (arena) still sees the intro lines before the new bytes. Inserts
//! stay idempotent, so a crash between rows and cursor is replayed harmlessly.
use rusqlite::{params, Connection};
use super::DbRead;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Bytes re-read before the cursor to seed a per-file tracker.
const LOOKBACK_BYTES: u64 = 1024 * 1024;


pub fn load_all(conn: &impl DbRead, backfill: &str) -> Result<HashMap<String, u64>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT file_path, last_position FROM backfill_cursors WHERE backfill = ?1",
        )
        .map_err(|e| format!("backfill cursor query prepare: {e}"))?;
    let rows = stmt
        .query_map(params![backfill], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("backfill cursor query: {e}"))?;
    let mut out = HashMap::new();
    for row in rows {
        let (path, position) = row.map_err(|e| format!("backfill cursor row: {e}"))?;
        out.insert(path, position.max(0) as u64);
    }
    Ok(out)
}

/// One transaction for all files in this backfill, called after the row
/// inserts have committed. Advancing a cursor never hides a failed insert:
/// the next launch re-reads from the last committed position.
pub fn save_all(
    conn: &Connection,
    backfill: &str,
    positions: &[(String, u64)],
) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "INSERT INTO backfill_cursors (backfill, file_path, last_position)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(backfill, file_path)
             DO UPDATE SET last_position = excluded.last_position",
        )
        .map_err(|e| format!("backfill cursor upsert prepare: {e}"))?;
    for (path, position) in positions {
        let position = i64::try_from(*position).unwrap_or(i64::MAX);
        stmt.execute(params![backfill, path, position])
            .map_err(|e| format!("backfill cursor upsert: {e}"))?;
    }
    Ok(())
}

/// Bytes to parse for one file plus the cursor to persist afterwards.
///
/// `None` means there is no new complete line. A file that shrank restarts at
/// 0, matching the watcher rotation rule. The returned window starts at the
/// lookback boundary; callers parse whole lines only (idempotent writes make
/// replaying lookback rows harmless).
pub fn read_window(path: &Path, saved: u64) -> Result<Option<(Vec<u8>, u64)>, String> {
    let mut file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let size = file
        .metadata()
        .map_err(|e| format!("cannot stat {}: {e}", path.display()))?
        .len();
    let start = if size < saved { 0 } else { saved };
    if start >= size {
        return Ok(None);
    }

    let read_from = start.saturating_sub(LOOKBACK_BYTES);
    file.seek(SeekFrom::Start(read_from))
        .map_err(|e| format!("cannot seek {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;

    // Skip the partial line at the lookback boundary, then stop at the last
    // complete line so a game mid-write is never consumed.
    let skip = if read_from > 0 {
        match buf.iter().position(|&b| b == b'\n') {
            Some(pos) => pos + 1,
            None => return Ok(None),
        }
    } else {
        0
    };
    let delta_offset = (start - read_from) as usize;
    let tail = &buf[delta_offset..];
    let Some(last_nl) = tail.iter().rposition(|&b| b == b'\n') else {
        return Ok(None);
    };
    let usable_end = delta_offset + last_nl + 1;
    let new_position = start + (usable_end - delta_offset) as u64;
    Ok(Some((buf[skip..usable_end].to_vec(), new_position)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_window_skips_unchanged_file_and_restarts_after_shrink() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-backfill-cursor-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Chat-26-12-06.log");
        std::fs::write(&path, "a\nb\n").unwrap();
        let (bytes, pos) = read_window(&path, 0).unwrap().unwrap();
        assert_eq!(bytes, b"a\nb\n");
        assert_eq!(pos, 4);
        assert!(read_window(&path, pos).unwrap().is_none());
        std::fs::write(&path, "c\n").unwrap();
        let (bytes, pos) = read_window(&path, pos).unwrap().unwrap();
        assert_eq!(bytes, b"c\n");
        assert_eq!(pos, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
