//! One canonical build-planner character identity contract.
//!
//! Every planner path that persists or reads a per-character key must resolve
//! the character's real server scope through this module instead of building
//! or splitting `Name@Unknown` aliases independently.
//!
//! Resolution order for `resolve(character_name, requested_server)`:
//! 1. A non-empty, non-`Unknown` requested server wins (the active/selected
//!    identity from the caller).
//! 2. The latest `character_item_snapshots` row for the name, when its
//!    `server_name` is a real server.
//! 3. The unique real server in `user_characters` for that name.
//! 4. Deterministic fallback to `Unknown` (`name@Unknown`) when no single real
//!    server can be determined: either no real server exists anywhere, or
//!    multiple real user-character servers remain with no snapshot to
//!    disambiguate (reported as `AmbiguousUserCharacters`, never an arbitrary
//!    guess). The fallback is a real canonical scope, not a compatibility
//!    alias for a known real server.

use super::DbRead;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

/// How the canonical server scope was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CharacterIdentitySource {
    RequestedServer,
    LatestSnapshot,
    UniqueUserCharacter,
    AmbiguousUserCharacters,
    UnknownFallback,
}

/// Canonical planner identity shared by backend commands, lifecycle cleanup,
/// migration, and the frontend identity API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CanonicalCharacterIdentity {
    pub character_name: String,
    pub server_name: String,
    pub character_id: String,
    pub source: CharacterIdentitySource,
}

/// Return the trimmed real server name, or `None` for blank/`Unknown`.
pub fn real_server_name(server_name: &str) -> Option<&str> {
    let trimmed = server_name.trim();
    (!trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("Unknown")).then_some(trimmed)
}

/// Split a stored or requested planner key at its final `@` into the character
/// name and optional real server scope (`Unknown`/blank yields `None`).
pub fn split_character_id(character_id: &str) -> (&str, Option<&str>) {
    let (name, server) = character_id.rsplit_once('@').unwrap_or((character_id, ""));
    (name, real_server_name(server))
}

impl CanonicalCharacterIdentity {
    /// Deterministic last-resort identity for a character with no single real
    /// server (none or ambiguous user-character rows). This is a canonical
    /// scope, not a compatibility alias for a known real server.
    pub fn fallback(character_name: &str) -> Self {
        Self {
            character_name: character_name.to_string(),
            server_name: "Unknown".to_string(),
            character_id: format!("{character_name}@Unknown"),
            source: CharacterIdentitySource::UnknownFallback,
        }
    }

    /// Resolve the canonical identity for a character name and optional
    /// active/requested server. See the module policy for precedence.
    pub fn resolve(
        conn: &impl DbRead,
        character_name: &str,
        requested_server: Option<&str>,
    ) -> rusqlite::Result<Self> {
        if let Some(server) = requested_server.and_then(real_server_name) {
            return Ok(Self {
                character_name: character_name.to_string(),
                server_name: server.to_string(),
                character_id: format!("{character_name}@{server}"),
                source: CharacterIdentitySource::RequestedServer,
            });
        }

        let table_exists = |name: &str| -> rusqlite::Result<bool> {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                [name],
                |row| row.get(0),
            )
        };
        let snapshot_server: Option<String> = if table_exists("character_item_snapshots")? {
            conn.query_row(
                "SELECT server_name FROM character_item_snapshots
                 WHERE character_name = ?1
                   AND TRIM(server_name) <> ''
                   AND LOWER(TRIM(server_name)) <> 'unknown'
                 ORDER BY snapshot_timestamp DESC, id DESC LIMIT 1",
                rusqlite::params![character_name],
                |row| row.get(0),
            )
            .optional()?
        } else {
            None
        };
        if let Some(server) = snapshot_server.as_deref().and_then(real_server_name) {
            return Ok(Self {
                character_name: character_name.to_string(),
                server_name: server.to_string(),
                character_id: format!("{character_name}@{server}"),
                source: CharacterIdentitySource::LatestSnapshot,
            });
        }

        let mut real_servers: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();
        if table_exists("user_characters")? {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT server_name FROM user_characters
                 WHERE character_name = ?1 ORDER BY server_name",
            )?;
            let rows = stmt.query_map([character_name], |row| row.get::<_, String>(0))?;
            for row in rows {
                let server = row?;
                if let Some(real) = real_server_name(&server) {
                    real_servers.insert(real.to_string());
                }
            }
        }
        if real_servers.len() == 1 {
            let server = real_servers.into_iter().next().unwrap_or_default();
            return Ok(Self {
                character_id: format!("{character_name}@{server}"),
                character_name: character_name.to_string(),
                server_name: server,
                source: CharacterIdentitySource::UniqueUserCharacter,
            });
        }

        let mut fallback = Self::fallback(character_name);
        fallback.source = if real_servers.is_empty() {
            CharacterIdentitySource::UnknownFallback
        } else {
            CharacterIdentitySource::AmbiguousUserCharacters
        };
        Ok(fallback)
    }

    /// Resolve a planner `Name@Server` request string through the same
    /// canonical policy. Legacy `Name@Unknown`/blank suffixes are treated as an
    /// unset requested server.
    pub fn from_character_id(conn: &impl DbRead, character_id: &str) -> rusqlite::Result<Self> {
        let (name, server) = split_character_id(character_id);
        Self::resolve(conn, name, server)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn
    }

    fn seed_snapshot(conn: &Connection, name: &str, server: &str, ts: i64) {
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (?1, ?2, ?3, '{}')",
            rusqlite::params![name, server, ts],
        )
        .unwrap();
    }

    fn seed_user(conn: &Connection, name: &str, server: &str) {
        conn.execute(
            "INSERT OR IGNORE INTO user_characters (character_name, server_name, source)
             VALUES (?1, ?2, 'manual')",
            rusqlite::params![name, server],
        )
        .unwrap();
    }

    #[test]
    fn explicit_real_server_wins() {
        let conn = setup();
        seed_snapshot(&conn, "Alice", "Dreva", 1);
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", Some("Zoltan")).unwrap();
        assert_eq!(identity.character_id, "Alice@Zoltan");
        assert_eq!(identity.source, CharacterIdentitySource::RequestedServer);
    }

    #[test]
    fn unset_or_unknown_server_uses_latest_real_snapshot() {
        let conn = setup();
        seed_user(&conn, "Alice", "Dreva");
        seed_snapshot(&conn, "Alice", "Dreva", 1);
        seed_snapshot(&conn, "Alice", "Zoltan", 2);
        for requested in [None, Some(""), Some("Unknown"), Some("  ")] {
            let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", requested).unwrap();
            assert_eq!(identity.character_id, "Alice@Zoltan");
            assert_eq!(identity.source, CharacterIdentitySource::LatestSnapshot);
        }
    }

    #[test]
    fn non_real_latest_snapshot_falls_through_to_unique_user_server() {
        let conn = setup();
        seed_user(&conn, "Alice", "Dreva");
        seed_snapshot(&conn, "Alice", "Unknown", 3);
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Dreva");
        assert_eq!(
            identity.source,
            CharacterIdentitySource::UniqueUserCharacter
        );
    }

    #[test]
    fn no_real_server_falls_back_to_unknown() {
        let conn = setup();
        seed_user(&conn, "Alice", "Unknown");
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Unknown");
        assert_eq!(identity.source, CharacterIdentitySource::UnknownFallback);
    }

    #[test]
    fn ambiguous_real_servers_do_not_guess_and_use_deterministic_fallback() {
        let conn = setup();
        seed_user(&conn, "Alice", "Dreva");
        seed_user(&conn, "Alice", "Zoltan");
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Unknown");
        assert_eq!(
            identity.source,
            CharacterIdentitySource::AmbiguousUserCharacters
        );
    }

    #[test]
    fn from_character_id_treats_unknown_and_blank_as_unset() {
        let conn = setup();
        seed_user(&conn, "Alice", "Dreva");
        for raw in ["Alice@Dreva", "Alice@Unknown", "Alice@", "Alice"] {
            let identity = CanonicalCharacterIdentity::from_character_id(&conn, raw).unwrap();
            assert_eq!(identity.character_id, "Alice@Dreva");
            assert_eq!(identity.character_name, "Alice");
            assert_eq!(identity.server_name, "Dreva");
        }
    }

    #[test]
    fn whitespace_server_rows_dedupe_to_a_unique_real_server() {
        let conn = setup();
        seed_user(&conn, "Alice", "Dreva");
        seed_user(&conn, "Alice", " Dreva ");
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Dreva");
        assert_eq!(
            identity.source,
            CharacterIdentitySource::UniqueUserCharacter
        );
    }
}
