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
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

fn table_exists(conn: &impl DbRead, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )
}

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
        let character_name = character_name.trim();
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
        // The name is an identity key: trim once (Unicode) so every query
        // and returned identity below uses the clean form (TODO 55).
        let character_name = character_name.trim();
        if let Some(server) = requested_server.and_then(real_server_name) {
            return Ok(Self {
                character_name: character_name.to_string(),
                server_name: server.to_string(),
                character_id: format!("{character_name}@{server}"),
                source: CharacterIdentitySource::RequestedServer,
            });
        }

        let snapshot_server: Option<String> = if table_exists(conn, "character_item_snapshots")? {
            conn.query_row(
                "SELECT server_name FROM character_item_snapshots
                 WHERE character_name = ?1
                   AND TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) <> ''
                   AND LOWER(TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12))) <> 'unknown'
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
        if table_exists(conn, "user_characters")? {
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

/// Return the deterministic `Name@Unknown` key only when the current
/// source-backed canonical resolution of `identity.character_name` (with no
/// requested server) uniquely selects `identity`'s real server. This is the
/// transition from v111's preserved Unknown fallback to a newly discovered real
/// server; ambiguous/multi-server fallback rows stay shared under their
/// fallback key, and an unrelated explicit requested server never steals them.
pub fn planner_legacy_fallback_alias(
    conn: &impl DbRead,
    identity: &CanonicalCharacterIdentity,
) -> rusqlite::Result<Option<String>> {
    if real_server_name(&identity.server_name).is_none() {
        return Ok(None);
    }
    let unset = CanonicalCharacterIdentity::resolve(conn, &identity.character_name, None)?;
    if real_server_name(&unset.server_name).is_none() || unset.character_id != identity.character_id
    {
        return Ok(None);
    }
    let legacy = CanonicalCharacterIdentity::fallback(&identity.character_name).character_id;
    Ok((legacy != identity.character_id).then_some(legacy))
}

/// Move every planner row keyed by `from` onto `to`. Presets follow in place,
/// preserving ids and history. Remembered-gear conflicts keep an existing row
/// at `to` (the canonical/real-server row wins) and remove the alias key.
/// Callers own the surrounding write transaction; v111 runs this inside its
/// migration transaction and runtime writers use `BEGIN IMMEDIATE`.
fn rekey_planner_rows(conn: &Connection, from: &str, to: &str) -> rusqlite::Result<()> {
    if from == to {
        return Ok(());
    }
    if table_exists(conn, "build_presets")? {
        conn.execute(
            "UPDATE build_presets SET character_id = ?1 WHERE character_id = ?2",
            rusqlite::params![to, from],
        )?;
    }
    if table_exists(conn, "build_remembered_gear")? {
        conn.execute(
            "INSERT OR IGNORE INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint, augment_power, updated_at)
             SELECT ?1, equip_slot, item_id, fingerprint, augment_power, updated_at
             FROM build_remembered_gear
             WHERE character_id = ?2",
            rusqlite::params![to, from],
        )?;
        conn.execute(
            "DELETE FROM build_remembered_gear WHERE character_id = ?1",
            rusqlite::params![from],
        )?;
    }
    Ok(())
}

/// Canonicalize every distinct raw planner key in `build_presets` and
/// `build_remembered_gear`, including non-canonical whitespace-padded server
/// scopes from legacy writers. Used by the v111 migration transaction.
pub fn canonicalize_planner_identities(conn: &Connection) -> rusqlite::Result<()> {
    let mut raw_keys = std::collections::BTreeSet::new();
    for table in ["build_presets", "build_remembered_gear"] {
        if !table_exists(conn, table)? {
            continue;
        }
        let mut stmt = conn.prepare(&format!(
            "SELECT DISTINCT character_id FROM {table} WHERE TRIM(character_id, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) <> ''"
        ))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            raw_keys.insert(row?);
        }
    }
    for raw in raw_keys {
        let canonical = CanonicalCharacterIdentity::from_character_id(conn, &raw)?;
        if canonical.character_id != raw {
            rekey_planner_rows(conn, &raw, &canonical.character_id)?;
        }
    }
    Ok(())
}

/// Re-key runtime fallback planner rows after a character discovers a uniquely
/// resolved real server. Must run on a write connection inside the caller's
/// write transaction.
pub fn reconcile_planner_character_identity(
    conn: &Connection,
    identity: &CanonicalCharacterIdentity,
) -> rusqlite::Result<()> {
    if let Some(legacy) = planner_legacy_fallback_alias(conn, identity)? {
        rekey_planner_rows(conn, &legacy, &identity.character_id)?;
    }
    Ok(())
}

/// Resolve `character_name` on a write connection and reconcile any legacy
/// fallback planner rows before returning the canonical identity.
pub fn reconcile_planner_character(
    conn: &Connection,
    character_name: &str,
    requested_server: Option<&str>,
) -> rusqlite::Result<CanonicalCharacterIdentity> {
    let identity = CanonicalCharacterIdentity::resolve(conn, character_name, requested_server)?;
    reconcile_planner_character_identity(conn, &identity)?;
    Ok(identity)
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

    /// Whitespace alignment (TODO 55): a padded requested character name
    /// resolves against the clean stored rows and returns the trimmed
    /// identity (the name is an identity key, never stored verbatim).
    #[test]
    fn resolve_trims_character_name_parameter() {
        let conn = setup();
        seed_snapshot(&conn, "Alice", "Dreva", 1);
        let identity = CanonicalCharacterIdentity::resolve(&conn, " Alice ", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Dreva");
        assert_eq!(identity.character_name, "Alice");
        // fallback() builds identity keys too: trim there as well.
        let fallback = CanonicalCharacterIdentity::fallback(" Alice ");
        assert_eq!(fallback.character_id, "Alice@Unknown");
        assert_eq!(fallback.character_name, "Alice");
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

    #[test]
    fn runtime_reconcile_moves_fallback_rows_after_real_identity_discovery() {
        let conn = setup();
        conn.execute_batch(
            "INSERT INTO build_presets (character_id, name) VALUES
                ('Alice@Unknown', 'FallbackBuild'),
                ('Alice@Dreva', 'RealBuild');
             INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint, updated_at)
             VALUES
                ('Alice@Unknown', 'Head', 1, '1|H|Epic|', '2026-01-01'),
                ('Alice@Unknown', 'Chest', 2, '2|C|Epic|', '2026-01-02'),
                ('Alice@Dreva', 'Head', 9, '9|H|Epic|', '2026-01-03');",
        )
        .unwrap();
        seed_snapshot(&conn, "Alice", "Dreva", 1);
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Dreva");
        assert_eq!(
            planner_legacy_fallback_alias(&conn, &identity).unwrap(),
            Some("Alice@Unknown".to_string())
        );

        reconcile_planner_character_identity(&conn, &identity).unwrap();
        let presets: Vec<(String, String)> = conn
            .prepare("SELECT character_id, name FROM build_presets ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            presets,
            vec![
                ("Alice@Dreva".into(), "FallbackBuild".into()),
                ("Alice@Dreva".into(), "RealBuild".into()),
            ]
        );
        let remembered: Vec<(String, String, i64)> = conn
            .prepare(
                "SELECT character_id, equip_slot, item_id
                 FROM build_remembered_gear ORDER BY equip_slot",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            remembered,
            vec![
                ("Alice@Dreva".into(), "Chest".into(), 2),
                ("Alice@Dreva".into(), "Head".into(), 9),
            ]
        );
        // Idempotent: a second reconcile leaves the canonical rows alone.
        reconcile_planner_character_identity(&conn, &identity).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM build_remembered_gear", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn runtime_reconcile_preserves_ambiguous_and_explicit_server_fallback_owners() {
        let conn = setup();
        seed_user(&conn, "Alice", "Dreva");
        seed_user(&conn, "Alice", "Zoltan");
        conn.execute_batch(
            "INSERT INTO build_presets (character_id, name)
                VALUES ('Alice@Unknown', 'SharedFallback');
             INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES ('Alice@Unknown', 'Head', 1, '1|H|Epic|');",
        )
        .unwrap();

        let fallback = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(
            fallback.source,
            CharacterIdentitySource::AmbiguousUserCharacters
        );
        assert_eq!(
            planner_legacy_fallback_alias(&conn, &fallback).unwrap(),
            None
        );
        reconcile_planner_character_identity(&conn, &fallback).unwrap();

        let requested = CanonicalCharacterIdentity::resolve(&conn, "Alice", Some("Dreva")).unwrap();
        assert_eq!(requested.character_id, "Alice@Dreva");
        assert_eq!(
            planner_legacy_fallback_alias(&conn, &requested).unwrap(),
            None,
            "an explicit server must not steal another server's shared fallback rows"
        );
        reconcile_planner_character_identity(&conn, &requested).unwrap();

        let preset_owner: String = conn
            .query_row("SELECT character_id FROM build_presets", [], |r| r.get(0))
            .unwrap();
        let gear_owner: String = conn
            .query_row("SELECT character_id FROM build_remembered_gear", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(preset_owner, "Alice@Unknown");
        assert_eq!(gear_owner, "Alice@Unknown");
    }
}
