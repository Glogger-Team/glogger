//! Shared migrated-schema template for Rust DB tests.
//!
//! The full v1 → head migration chain runs once per test binary on the first
//! access and is serialized to an in-memory SQLite image. Per-test helpers
//! deserialize their own independent copy (in-memory) or write the image to a
//! temp file (file-backed pools), so setup is O(image copy) instead of
//! O(migration chain) while every test still gets an isolated, mutable DB with
//! the exact head schema, rows, and `schema_migrations` state.
//!
//! Tests that exercise migration behavior itself (legacy fixtures, chain-head
//! assertions, idempotence) must keep calling `run_migrations` directly.

use rusqlite::{Connection, MAIN_DB};
use std::path::Path;
use std::sync::LazyLock;

/// Serialized SQLite image of a freshly migrated in-memory database.
/// Built once per test binary; read-only after initialization.
static TEMPLATE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut conn = Connection::open_in_memory().expect("open template db");
    crate::db::migrations::run_migrations(&conn, None).expect("migrate template db");
    conn.serialize(MAIN_DB)
        .expect("serialize template db")
        .to_vec()
});

/// Fresh in-memory connection holding an independent copy of the migrated
/// template schema and rows.
pub(crate) fn connection() -> Connection {
    let mut conn = Connection::open_in_memory().expect("open test db");
    conn.deserialize_read_exact(MAIN_DB, TEMPLATE.as_slice(), TEMPLATE.len(), false)
        .expect("deserialize template db");
    conn
}

/// Write the migrated template image to `path` so a file-backed pool can open
/// a pre-migrated database (its no-op migration check still runs via
/// `init_pool`).
pub(crate) fn write_file(path: &Path) -> std::io::Result<()> {
    std::fs::write(path, TEMPLATE.as_slice())
}
