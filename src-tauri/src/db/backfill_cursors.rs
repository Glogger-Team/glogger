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


/// Stable, unique namespace for one backfill's cursor rows. Adding a new
/// incremental backfill requires a variant here (compile-time reminder) and
/// a step in `spawn_startup_backfills`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackfillKind {
    CombatWisdom,
    Roulette,
    Arena,
    WordsOfPower,
}

impl BackfillKind {
    #[cfg(test)]
    pub const ALL: [Self; 4] = [
        Self::CombatWisdom,
        Self::Roulette,
        Self::Arena,
        Self::WordsOfPower,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::CombatWisdom => "combat-wisdom",
            Self::Roulette => "roulette",
            Self::Arena => "arena",
            Self::WordsOfPower => "words-of-power",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Cursor {
    pub position: u64,
    /// File creation (or modified) stamp; a changed stamp means rotation,
    /// even when the new file has already grown past the stored position.
    pub identity: Option<String>,
}

pub fn load_all(conn: &impl DbRead, backfill: BackfillKind) -> Result<HashMap<String, Cursor>, String> {
    let ns = backfill.key();
    let mut out = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT file_path, last_position FROM backfill_cursors WHERE backfill = ?1")
            .map_err(|e| format!("backfill cursor query prepare: {e}"))?;
        let rows = stmt
            .query_map(params![ns], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(|e| format!("backfill cursor query: {e}"))?;
        for row in rows {
            let (path, position) = row.map_err(|e| format!("backfill cursor row: {e}"))?;
            out.insert(
                path,
                Cursor {
                    position: position.max(0) as u64,
                    identity: None,
                },
            );
        }
    }
    let mut stmt = conn
        .prepare("SELECT file_path, identity FROM backfill_file_identity WHERE backfill = ?1")
        .map_err(|e| format!("backfill identity query prepare: {e}"))?;
    let rows = stmt
        .query_map(params![ns], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .map_err(|e| format!("backfill identity query: {e}"))?;
    for row in rows {
        let (path, identity) = row.map_err(|e| format!("backfill identity row: {e}"))?;
        if let Some(cursor) = out.get_mut(&path) {
            cursor.identity = identity;
        }
    }
    Ok(out)
}

/// One transaction for all files in this backfill, called after the row
/// inserts have committed. Advancing a cursor never hides a failed insert:
/// the next launch re-reads from the last committed position.
pub fn save_all(
    conn: &Connection,
    backfill: BackfillKind,
    positions: &[(String, u64, String)],
) -> Result<(), String> {
    let ns = backfill.key();
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO backfill_cursors (backfill, file_path, last_position)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(backfill, file_path)
                 DO UPDATE SET last_position = excluded.last_position",
            )
            .map_err(|e| format!("backfill cursor upsert prepare: {e}"))?;
        for (path, position, _) in positions {
            let position = i64::try_from(*position).unwrap_or(i64::MAX);
            stmt.execute(params![ns, path, position])
                .map_err(|e| format!("backfill cursor upsert: {e}"))?;
        }
    }
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO backfill_file_identity (backfill, file_path, identity)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(backfill, file_path)
                 DO UPDATE SET identity = excluded.identity",
            )
            .map_err(|e| format!("backfill identity upsert prepare: {e}"))?;
        for (path, _, identity) in positions {
            stmt.execute(params![ns, path, identity])
                .map_err(|e| format!("backfill identity upsert: {e}"))?;
        }
    }
    Ok(())
}

fn stamp(time: std::io::Result<std::time::SystemTime>) -> Option<String> {
    time.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis().to_string())
}

/// Fingerprint of a fixed prefix plus the creation stamp. Stable across
/// appends once the file is at least 128 bytes; shorter files may change
/// identity as they grow (the first run then re-reads them; inserts are
/// idempotent). Replaced or rewritten files change identity.
fn file_identity(path: &Path) -> String {
    // Creation time is stable across appends; fall back to modified time on
    // filesystems without it (a later append may then cause one extra
    // idempotent re-scan, never lost rows).
    let meta = std::fs::metadata(path).ok();
    let created = meta
        .as_ref()
        .and_then(|m| stamp(m.created()))
        .or_else(|| meta.as_ref().and_then(|m| stamp(m.modified())))
        .unwrap_or_default();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Ok(mut file) = File::open(path) {
        let mut head = [0u8; 128];
        if let Ok(n) = file.read(&mut head) {
            for byte in &head[..n] {
                hash ^= *byte as u64;
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    format!("{hash:x}:{created}")
}

/// Bytes to parse for one file, the cursor to persist, and the file identity.
///
/// `None` means there is no new complete line. Rotation (changed prefix or
/// shrunken file) restarts at 0; the returned window starts at the lookback
/// boundary so a per-file tracker still sees intros before the saved byte.
pub fn read_window(path: &Path, saved: &Cursor) -> Result<Option<(Vec<u8>, u64, String)>, String> {
    let mut file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
    let identity = file_identity(path);
    let size = meta.len();
    let rotated = saved
        .identity
        .as_deref()
        .is_some_and(|old| !old.is_empty() && old != identity);
    let start = if rotated || size < saved.position {
        0
    } else {
        saved.position
    };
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
    // complete line so a game mid-write is never consumed. A truncate between
    // metadata() and read_to_end() shortens buf: checked indexing skips that
    // file rather than panicking, and its cursor stays put for the next run.
    let skip = if read_from > 0 {
        match buf.iter().position(|&b| b == b'\n') {
            Some(pos) => pos + 1,
            None => return Ok(None),
        }
    } else {
        0
    };
    let delta_offset = (start - read_from) as usize;
    // The lookback must start before the saved cursor. If the first newline
    // in the window is after that boundary, the file has no complete line in
    // the delta; do not advance the cursor and drop the prefix.
    if skip > delta_offset {
        return Ok(None);
    }
    let Some(tail) = buf.get(delta_offset..) else {
        return Ok(None);
    };
    let Some(last_nl) = tail.iter().rposition(|&b| b == b'\n') else {
        return Ok(None);
    };
    let usable_end = delta_offset + last_nl + 1;
    let new_position = start + (usable_end - delta_offset) as u64;
    Ok(Some((buf[skip..usable_end].to_vec(), new_position, identity)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn cursor_skips_unchanged_restarts_on_shrink_and_rotation() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-backfill-cursor-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Chat-26-12-06.log");
        std::fs::write(&path, "a\nb\n").unwrap();
        let (bytes, pos, identity) = read_window(&path, &Cursor { position: 0, identity: None })
            .unwrap()
            .unwrap();
        assert_eq!(bytes, b"a\nb\n");
        assert_eq!(pos, 4);
        let cursor = Cursor {
            position: pos,
            identity: Some(identity.clone()),
        };
        assert!(read_window(&path, &cursor).unwrap().is_none());

        thread::sleep(Duration::from_millis(5));
        std::fs::write(&path, "c\n").unwrap();
        let (bytes, pos, identity2) = read_window(&path, &cursor).unwrap().unwrap();
        assert_eq!(bytes, b"c\n");
        assert_eq!(pos, 2);

        // Rotation replaces the file: a new created stamp forces byte 0 even
        // when the replacement has already grown past the old cursor.
        thread::sleep(Duration::from_millis(10));
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "z\n".repeat(5000)).unwrap();
        let rotated = Cursor {
            position: pos,
            identity: Some(identity2.clone()),
        };
        let (bytes, _, new_identity) = read_window(&path, &rotated).unwrap().unwrap();
        assert!(bytes.starts_with(b"z\n"), "rotation must restart at byte 0");
        assert_ne!(new_identity, identity2);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lookback_window_is_line_aligned_and_advances_only_the_new_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-backfill-lookback-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Chat-26-12-06.log");
        let content = "x\n".repeat(600_000);
        std::fs::write(&path, content.as_bytes()).unwrap();
        let (_, end, identity) = read_window(&path, &Cursor { position: 0, identity: None })
            .unwrap()
            .unwrap();
        let saved = end - 100;
        let (bytes, new_position, _) = read_window(
            &path,
            &Cursor {
                position: saved,
                identity: Some(identity),
            },
        )
        .unwrap()
        .unwrap();
        assert!(bytes.len() > 100, "lookback must be included");
        assert_eq!(new_position, end);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn append_to_short_file_keeps_the_cursor() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-backfill-append-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Chat-26-12-06.log");
        let initial = format!("{}\n", "a".repeat(200));
        std::fs::write(&path, initial.as_bytes()).unwrap();
        let (_, position, identity) = read_window(&path, &Cursor { position: 0, identity: None })
            .unwrap()
            .unwrap();
        std::fs::write(&path, format!("{initial}b\n")).unwrap();
        let (bytes, new_position, next_identity) = read_window(
            &path,
            &Cursor {
                position,
                identity: Some(identity.clone()),
            },
        )
        .unwrap()
        .unwrap();
        assert!(bytes.ends_with(b"b\n"), "new bytes must be in the window");
        assert_eq!(new_position, (initial.len() + 2) as u64);
        assert_eq!(next_identity, identity, "append must not reset the cursor");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn namespace_keys_are_unique() {
        let mut keys: Vec<&str> = BackfillKind::ALL.iter().map(|k| k.key()).collect();
        keys.sort_unstable();
        let unique: std::collections::BTreeSet<&str> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len(), "cursor namespaces must be unique");
    }

    #[test]
    fn long_line_without_newline_inside_window_does_not_advance() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-backfill-longline-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Chat-26-12-06.log");
        std::fs::write(&path, format!("{}\n", "a".repeat(2 * 1024 * 1024))).unwrap();
        let saved = Cursor {
            position: 3 * 1024 * 1024 / 2,
            identity: None,
        };
        assert!(read_window(&path, &saved).unwrap().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
