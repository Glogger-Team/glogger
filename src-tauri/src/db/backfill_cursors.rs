//! Byte cursors for the idempotent startup backfills.
//!
//! Each backfill records how far it has read in each `Chat-*.log`. Later
//! launches read only the tail, with a fixed lookback so a stateful per-file
//! tracker (arena) still sees the intro lines before the new bytes. Inserts
//! stay idempotent, so a crash between rows and cursor is replayed harmlessly.
use super::DbRead;
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Bytes re-read before the cursor to seed a per-file tracker.
const LOOKBACK_BYTES: u64 = 1024 * 1024;

/// Stable, unique namespace for one backfill's cursor rows. Variants, keys,
/// and `ALL` come from one table, so a duplicate key is a compile error and
/// the generated chain iterates every variant.
macro_rules! backfill_kinds {
    ($(($module:ident, $variant:ident, $key:literal)),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum BackfillKind {
            $($variant),+
        }

        const fn str_eq(a: &str, b: &str) -> bool {
            let a = a.as_bytes();
            let b = b.as_bytes();
            if a.len() != b.len() {
                return false;
            }
            let mut i = 0;
            while i < a.len() {
                if a[i] != b[i] {
                    return false;
                }
                i += 1;
            }
            true
        }

        const fn keys_unique(keys: &[&str]) -> bool {
            let mut i = 0;
            while i < keys.len() {
                let mut j = i + 1;
                while j < keys.len() {
                    if str_eq(keys[i], keys[j]) {
                        return false;
                    }
                    j += 1;
                }
                i += 1;
            }
            true
        }

        const _: () = assert!(keys_unique(&[$($key),+]), "duplicate backfill cursor namespace");

        impl BackfillKind {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key),+
                }
            }
        }
        $(
            pub mod $module {
                /// Load this backfill's rows; the namespace is fixed by the module.
                pub fn load(
                    conn: &impl crate::db::DbRead,
                ) -> Result<std::collections::HashMap<String, super::Cursor>, String> {
                    super::load_all(conn, super::BackfillKind::$variant)
                }

                /// Save this backfill's rows; the namespace is fixed by the module.
                pub fn save(
                    conn: &rusqlite::Connection,
                    positions: &[(String, u64, String)],
                ) -> Result<(), String> {
                    super::save_all(conn, super::BackfillKind::$variant, positions)
                }
            }
        )+
    };
}

backfill_kinds!(
    (combat_wisdom, CombatWisdom, "combat-wisdom"),
    (roulette, Roulette, "roulette"),
    (arena, Arena, "arena"),
    (words_of_power, WordsOfPower, "words-of-power"),
);

#[derive(Debug, Clone)]
pub struct Cursor {
    pub position: u64,
    /// File creation (or modified) stamp; a changed stamp means rotation,
    /// even when the new file has already grown past the stored position.
    pub identity: Option<String>,
}

fn load_all(conn: &impl DbRead, backfill: BackfillKind) -> Result<HashMap<String, Cursor>, String> {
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
fn save_all(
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
    // filesystems without it. There, every append changes the identity and
    // causes a full re-scan of that file — slower but never lost rows.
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
    // An upgraded cursor without an identity row cannot prove the file is the
    // same one; rescan from 0 when it has a complete line (persisting a fresh
    // identity), otherwise the next launch retries.
    let identity_missing = saved.identity.as_deref().is_none_or(|s| s.is_empty());
    let rotated = !identity_missing && saved.identity.as_deref().is_some_and(|old| old != identity);
    let start = if identity_missing || rotated || size < saved.position {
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
    // The window may begin mid-line; replaying the whole lines found after
    // that boundary is idempotent. An over-long line's own bytes are already
    // seen before the cursor and are intentionally discarded.
    let Some(tail) = buf.get(delta_offset..) else {
        return Ok(None);
    };
    let Some(last_nl) = tail.iter().rposition(|&b| b == b'\n') else {
        return Ok(None);
    };
    // `new_position` always lands on a complete-line boundary.
    let usable_end = delta_offset + last_nl + 1;
    let new_position = start + (usable_end - delta_offset) as u64;
    Ok(Some((
        buf[skip..usable_end].to_vec(),
        new_position,
        identity,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Panic-safe temp-dir guard: `Drop` removes the directory (best-effort)
    /// even when an assertion unwinds.
    struct TempDirGuard {
        path: std::path::PathBuf,
    }

    impl std::ops::Deref for TempDirGuard {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn tmpdir(tag: &str) -> TempDirGuard {
        // Fresh per invocation: pid+counter alone is reused after PID recycle,
        // so a prior run whose best-effort Drop cleanup failed can leave a
        // same-named directory with stale fixtures. `create_dir` refuses to
        // reuse an existing directory; nanos keep the retried name distinct.
        loop {
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("{tag}_{}_{nanos}_{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break TempDirGuard { path: dir },
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("tmp dir {}: {e}", dir.display()),
            }
        }
    }

    /// Explicit mtime fixture so identity-change tests never rely on
    /// wall-clock sleeps (coarse filesystem timestamps / mtime fallback).
    fn set_mtime(path: &Path, secs: u64) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open temp log for mtime");
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .expect("set temp log mtime");
    }

    /// Log larger than `LOOKBACK_BYTES + saved.position`, with a distinct
    /// first line and numbered lines after it.
    fn large_log(header: &str, extra_bytes: u64) -> Vec<u8> {
        let target = LOOKBACK_BYTES * 2 + extra_bytes;
        let mut content = Vec::with_capacity(target as usize + 32);
        content.extend_from_slice(header.as_bytes());
        content.push(b'\n');
        let mut line = 0usize;
        while (content.len() as u64) < target {
            content.extend_from_slice(format!("line-{line:06}-payload\n").as_bytes());
            line += 1;
        }
        content
    }

    #[test]
    fn cursor_skips_unchanged_restarts_on_shrink_and_rotation() {
        let dir = tmpdir("glogger-backfill-cursor-test");
        let path = dir.join("Chat-26-12-06.log");
        std::fs::write(&path, "a\nb\n").unwrap();
        let (bytes, pos, identity) = read_window(
            &path,
            &Cursor {
                position: 0,
                identity: None,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(bytes, b"a\nb\n");
        assert_eq!(pos, 4);
        let cursor = Cursor {
            position: pos,
            identity: Some(identity.clone()),
        };
        assert!(read_window(&path, &cursor).unwrap().is_none());

        std::fs::write(&path, "c\n").unwrap();
        set_mtime(&path, 1_600_000_000);
        let (bytes, pos, identity2) = read_window(&path, &cursor).unwrap().unwrap();
        assert_eq!(bytes, b"c\n");
        assert_eq!(pos, 2);

        // A new identity restarts at byte 0 even when the saved position is
        // deep inside a file larger than lookback + position. With a periodic
        // or short replacement, resuming at the saved position still looks
        // like a valid restart, so only a unique first line detects it.
        let replacement_header = "ROTATED_FILE_HEADER";
        let replacement = large_log(replacement_header, 8192);
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, &replacement).unwrap();
        set_mtime(&path, 1_700_000_000);
        let rotated = Cursor {
            position: LOOKBACK_BYTES + 4096,
            identity: Some(identity2.clone()),
        };
        let (bytes, _, new_identity) = read_window(&path, &rotated).unwrap().unwrap();
        assert!(
            bytes.starts_with(replacement_header.as_bytes()),
            "rotation must restart at byte 0 of the replacement file"
        );
        assert_ne!(new_identity, identity2);
    }

    #[test]
    fn lookback_window_is_line_aligned_and_advances_only_the_new_bytes() {
        let dir = tmpdir("glogger-backfill-lookback-test");
        let path = dir.join("Chat-26-12-06.log");

        // `large_log` uses a 22-byte header followed by 20-byte numbered
        // lines. With saved = LOOKBACK + 4096, read_from = 4096 lands inside
        // line 203, so the window must begin with line 204.
        let mut content = large_log("LOOKBACK_ALIGN_HEADER", 8192);
        let saved = LOOKBACK_BYTES + 4096;
        content.extend_from_slice(b"BOUNDARY_MARKER_ONE\n");
        content.extend_from_slice(b"NEW_BYTES_ONE\n");
        content.extend_from_slice(b"NEW_BYTES_TWO\n");
        let complete_end = content.len() as u64;
        // The game can be mid-write: this fragment has no newline and must
        // stay outside both the emitted window and the persisted cursor.
        content.extend_from_slice(b"MID_WRITE_FRAGMENT");
        std::fs::write(&path, &content).unwrap();

        let (_, end, identity) = read_window(
            &path,
            &Cursor {
                position: 0,
                identity: None,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(end, complete_end);

        let (bytes, new_position, _) = read_window(
            &path,
            &Cursor {
                position: saved,
                identity: Some(identity),
            },
        )
        .unwrap()
        .unwrap();
        let boundary: &[u8] = b"BOUNDARY_MARKER_ONE\n";
        let new_tail: &[u8] = b"NEW_BYTES_TWO\n";
        let fragment: &[u8] = b"MID_WRITE_FRAGMENT";
        assert!(
            bytes.starts_with(b"line-000204-payload\n"),
            "lookback must start at the first complete line after the boundary"
        );
        assert!(
            bytes.windows(boundary.len()).any(|w| w == boundary),
            "bytes after the saved position must be in the window"
        );
        assert!(
            bytes.ends_with(new_tail),
            "window must stop at the last complete line"
        );
        assert!(
            !bytes.windows(fragment.len()).any(|w| w == fragment),
            "a mid-write fragment must never be emitted"
        );
        assert_eq!(new_position, complete_end);
    }

    #[test]
    fn lookback_skips_the_partial_line_at_the_read_boundary() {
        let dir = tmpdir("glogger-backfill-partial-line-test");
        let path = dir.join("Chat-26-12-06.log");

        // The first line spans `read_from` and the saved position, so the
        // lookback window opens mid-line. Only the lines after it are emitted.
        let header = "LOOKBACK_PARTIAL_HEADER";
        let mut content = header.as_bytes().to_vec();
        content.extend(std::iter::repeat_n(b'x', LOOKBACK_BYTES as usize + 256));
        content.push(b'\n');
        let expected: &[u8] = b"after-boundary-one\nafter-boundary-two\n";
        content.extend_from_slice(expected);
        std::fs::write(&path, &content).unwrap();

        let (_, _, identity) = read_window(
            &path,
            &Cursor {
                position: 0,
                identity: None,
            },
        )
        .unwrap()
        .unwrap();
        let saved = Cursor {
            position: LOOKBACK_BYTES + 128,
            identity: Some(identity),
        };
        let (bytes, new_position, _) = read_window(&path, &saved).unwrap().unwrap();
        assert_eq!(
            bytes.as_slice(),
            expected,
            "the line fragment before the first newline must be skipped"
        );
        assert_eq!(new_position, content.len() as u64);
    }

    #[test]
    fn append_to_short_file_keeps_the_cursor() {
        let dir = tmpdir("glogger-backfill-append-test");
        let path = dir.join("Chat-26-12-06.log");
        let initial = format!("{}\n", "a".repeat(200));
        std::fs::write(&path, initial.as_bytes()).unwrap();
        let created_supported = std::fs::metadata(&path)
            .and_then(|meta| meta.created())
            .is_ok();
        let (_, position, identity) = read_window(
            &path,
            &Cursor {
                position: 0,
                identity: None,
            },
        )
        .unwrap()
        .unwrap();
        std::fs::write(&path, format!("{initial}b\n")).unwrap();
        // Explicit mtime bump: on filesystems without creation time the
        // modified-time fallback must see a distinct stamp on append.
        set_mtime(&path, 1_600_000_000);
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
        if created_supported {
            assert_eq!(next_identity, identity, "append must not reset the cursor");
        } else {
            assert_ne!(
                next_identity, identity,
                "modified-time fallback rotates identity on append"
            );
        }
    }

    #[test]
    fn namespace_keys_are_unique() {
        let mut keys: Vec<&str> = BackfillKind::ALL.iter().map(|k| k.key()).collect();
        keys.sort_unstable();
        let unique: std::collections::BTreeSet<&str> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len(), "cursor namespaces must be unique");
    }

    #[test]
    fn missing_identity_forces_full_rescan() {
        let dir = tmpdir("glogger-backfill-noidentity-test");
        let path = dir.join("Chat-26-12-06.log");
        let header = "IDENTITY_RESCAN_HEADER";
        let content = large_log(header, 8192);
        std::fs::write(&path, &content).unwrap();

        let (bytes, position, identity) = read_window(
            &path,
            &Cursor {
                position: LOOKBACK_BYTES + 4096,
                identity: None,
            },
        )
        .unwrap()
        .unwrap();
        assert!(
            bytes.starts_with(header.as_bytes()),
            "missing identity must rescan from byte 0"
        );
        assert_eq!(position, content.len() as u64);
        assert!(!identity.is_empty());
    }

    #[test]
    fn per_domain_apis_are_isolated() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE backfill_cursors (
                backfill TEXT NOT NULL,
                file_path TEXT NOT NULL,
                last_position INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (backfill, file_path)
             );
             CREATE TABLE backfill_file_identity (
                backfill TEXT NOT NULL,
                file_path TEXT NOT NULL,
                identity TEXT,
                PRIMARY KEY (backfill, file_path)
             );",
        )
        .unwrap();
        let path = "Chat-26-12-06.log".to_string();
        arena::save(&conn, &[(path.clone(), 77, "arena-id".into())]).unwrap();
        assert!(roulette::load(&conn).unwrap().is_empty());
        assert!(combat_wisdom::load(&conn).unwrap().is_empty());
        assert!(words_of_power::load(&conn).unwrap().is_empty());
        assert_eq!(arena::load(&conn).unwrap()[&path].position, 77);
    }
    #[test]
    fn every_namespace_roundtrips_its_own_cursor() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE backfill_cursors (
                backfill TEXT NOT NULL,
                file_path TEXT NOT NULL,
                last_position INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (backfill, file_path)
             );
             CREATE TABLE backfill_file_identity (
                backfill TEXT NOT NULL,
                file_path TEXT NOT NULL,
                identity TEXT,
                PRIMARY KEY (backfill, file_path)
             );",
        )
        .unwrap();
        let path = "Chat-26-12-06.log".to_string();
        combat_wisdom::save(&conn, &[(path.clone(), 100, "id-0".into())]).unwrap();
        roulette::save(&conn, &[(path.clone(), 101, "id-1".into())]).unwrap();
        arena::save(&conn, &[(path.clone(), 102, "id-2".into())]).unwrap();
        words_of_power::save(&conn, &[(path.clone(), 103, "id-3".into())]).unwrap();
        for (position, expected_key) in [
            (100, "combat-wisdom"),
            (101, "roulette"),
            (102, "arena"),
            (103, "words-of-power"),
        ] {
            let key: String = conn
                .query_row(
                    "SELECT backfill FROM backfill_cursors WHERE file_path=?1 AND last_position=?2",
                    params![&path, position],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(key, expected_key);
        }
        for (loaded, position, identity) in [
            (combat_wisdom::load(&conn).unwrap(), 100, "id-0"),
            (roulette::load(&conn).unwrap(), 101, "id-1"),
            (arena::load(&conn).unwrap(), 102, "id-2"),
            (words_of_power::load(&conn).unwrap(), 103, "id-3"),
        ] {
            let cursor = &loaded[&path];
            assert_eq!(cursor.position, position);
            assert_eq!(cursor.identity.as_deref(), Some(identity));
        }
    }
}
