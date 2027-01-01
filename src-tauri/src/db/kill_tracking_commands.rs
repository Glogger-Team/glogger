/// Kill tracking queries — enemy kill stats and loot drop rates.
///
/// Three data scopes:
/// - "mine": the player's own observed kills (`enemy_kills` joined read-time to `item_transactions` receipts)
/// - "imported": aggregated data imported from other players' exports
///   (`imported_enemy_kills_agg` / `imported_enemy_kill_loot_agg`), tagged by
///   `source_label` so a re-import of the same file replaces rather than
///   double-counts
/// - "combined": mine + imported, summed
use super::game_state_commands::normalize_contract_ts;
use super::{DbPool, DbRead};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use tauri::State;

#[derive(Serialize, specta::Type)]
pub struct EnemyLootDrop {
    pub item_name: String,
    #[specta(type = u32)]
    pub total_quantity: i64,
    #[specta(type = u32)]
    pub times_dropped: i64,
    /// How many kills had this item drop (times_dropped / total_kills)
    pub drop_rate: f64,
}

#[derive(Serialize, specta::Type)]
pub struct EnemyKillStats {
    pub enemy_name: String,
    #[specta(type = u32)]
    pub total_kills: i64,
    pub loot: Vec<EnemyLootDrop>,
}

/// Which zone bucket a drop-rate query is scoped to. Drop rates vary by zone, so
/// stats are keyed by (enemy_name, zone). `All` ignores zone (sums across zones);
/// `Unknown` matches rows whose zone is NULL (kills recorded before zone capture);
/// `Zone(z)` matches a specific area key. From a command's `zone: Option<String>`:
/// absent = `All`, "" = `Unknown`, otherwise `Zone`.
enum ZoneFilter {
    All,
    Unknown,
    Zone(String),
}

impl ZoneFilter {
    fn from_opt(zone: Option<&str>) -> Self {
        match zone {
            None => ZoneFilter::All,
            Some("") => ZoneFilter::Unknown,
            Some(z) => ZoneFilter::Zone(z.to_string()),
        }
    }

    /// From a stored zone value: NULL → the Unknown bucket, a value → that zone.
    fn from_stored(zone: Option<String>) -> Self {
        match zone {
            None => ZoneFilter::Unknown,
            Some(z) => ZoneFilter::Zone(z),
        }
    }

    /// SQL appended after a `WHERE` that already constrains enemy_name; `col` is
    /// the qualified zone column. Uses an anonymous `?` placeholder (see `bind`).
    fn sql(&self, col: &str) -> String {
        match self {
            ZoneFilter::All => String::new(),
            ZoneFilter::Unknown => format!(" AND {col} IS NULL"),
            ZoneFilter::Zone(_) => format!(" AND {col} IS ?"),
        }
    }

    /// The bind value for the `Zone` case, appended after the enemy-name bind.
    fn bind(&self) -> Option<rusqlite::types::Value> {
        match self {
            ZoneFilter::Zone(z) => Some(rusqlite::types::Value::Text(z.clone())),
            _ => None,
        }
    }
}

/// Filter on the equipped combat-skill loadout recorded per kill. `All` ignores
/// it; `Match(loadout)` keeps that loadout PLUS the unattributed (NULL) baseline —
/// legacy + imported rows that have no loadout — so tables stay populated. From a
/// command's `combat_skills: Option<String>`: absent/"" = `All`, else `Match`.
enum LoadoutFilter {
    All,
    Match(String),
}

impl LoadoutFilter {
    fn from_opt(loadout: Option<&str>) -> Self {
        match loadout {
            Some(l) if !l.trim().is_empty() => LoadoutFilter::Match(l.trim().to_string()),
            _ => LoadoutFilter::All,
        }
    }

    /// Clause appended after an existing `WHERE …`; `col` is the qualified column.
    /// Anonymous `?` placeholder, bound after the zone bind (see `drop_binds`).
    fn sql(&self, col: &str) -> String {
        match self {
            LoadoutFilter::All => String::new(),
            LoadoutFilter::Match(_) => format!(" AND ({col} = ? OR {col} IS NULL)"),
        }
    }

    /// Standalone `WHERE …` for queries that don't otherwise filter.
    fn where_clause(&self, col: &str) -> String {
        match self {
            LoadoutFilter::All => String::new(),
            LoadoutFilter::Match(_) => format!(" WHERE ({col} = ? OR {col} IS NULL)"),
        }
    }

    fn bind(&self) -> Option<rusqlite::types::Value> {
        match self {
            LoadoutFilter::Match(l) => Some(rusqlite::types::Value::Text(l.clone())),
            _ => None,
        }
    }
}

fn drop_binds(
    enemy_name: &str,
    zf: &ZoneFilter,
    lf: &LoadoutFilter,
) -> Vec<rusqlite::types::Value> {
    let mut binds = vec![rusqlite::types::Value::Text(enemy_name.to_string())];
    if let Some(b) = zf.bind() {
        binds.push(b);
    }
    if let Some(b) = lf.bind() {
        binds.push(b);
    }
    binds
}

/// Read-time kill↔receipt join predicate (sole owner of the match rule).
///
/// A ledger row `ledger` belongs to kill `kill` iff all hold: same
/// (character, server), `from_entity_id` equals the kill's entity id, the
/// receipt falls in the kill's inclusive 30-minute loot window, and no
/// newer same-entity kill also covers the receipt (newest-kill-wins;
/// replicates the retired `latest_eligible_kill_id` resolution, including
/// the CAST wart: non-numeric entity ids CAST to 0/NULL and never match).
/// No context/source filter: replicates the retired kill-side heal
/// predicate exactly (in practice only chat loot rows carry
/// `from_entity_id`).
///
/// Family-aware, mirroring the `death_veto_window_on` disposition: the two
/// window arms are independent disjuncts so neither family's shape leaks
/// into the other's comparison. The full arm fires only when both stamps
/// carry a date (`length > 8`) and is byte-identical to the old
/// lexicographic window for space/space rows. The time arm fires only for
/// time-only kills (`length = 8`, Player.log era, date unrecoverable) and
/// compares the receipt's time-of-day — whatever family the receipt
/// arrived in — against the kill's 30-minute time-of-day window, so legacy
/// loot is visible to the readers and to the death-veto guard below (a
/// looted time-only kill is never vetoed). The anti-join keeps its raw
/// shape and gains one dated-wins disjunct: a dated same-entity kill whose
/// full window contains the receipt claims it from a time-only kill, so an
/// evening `2x:xx:xx` kill (which sorts after every dated stamp and could
/// never lose the raw comparison) cannot double-attribute a dated kill's
/// loot. Accepted limits (documented, not silent): midnight wraparound
/// (kill 23:58, receipt 00:05) misses in the time arm while full-date rows
/// order correctly in the full arm.
///
/// `kill`/`ledger` are the SQL aliases at the call site. Every mine-scope
/// reader and the death veto below build their match from this, so the
/// call sites cannot drift.
pub(crate) fn kill_receipt_join_on(kill: &str, ledger: &str) -> String {
    format!(
        "{ledger}.character_name = {kill}.character_name \
         AND {ledger}.server_name = {kill}.server_name \
         AND {ledger}.from_entity_id = CAST({kill}.enemy_entity_id AS INTEGER) \
         AND ((length({kill}.killed_at) > 8 AND length({ledger}.timestamp) > 8 \
         AND {ledger}.timestamp >= {kill}.killed_at \
         AND {ledger}.timestamp <= datetime({kill}.killed_at, '+30 minutes')) \
         OR (length({kill}.killed_at) = 8 \
         AND time({ledger}.timestamp) >= time({kill}.killed_at) \
         AND time({ledger}.timestamp) <= time({kill}.killed_at, '+30 minutes'))) \
         AND NOT EXISTS ( \
           SELECT 1 FROM enemy_kills k2 \
            WHERE k2.character_name = {kill}.character_name \
              AND k2.server_name = {kill}.server_name \
              AND k2.enemy_entity_id = {kill}.enemy_entity_id \
              AND ((k2.killed_at > {kill}.killed_at AND k2.killed_at <= {ledger}.timestamp) \
               OR (length({kill}.killed_at) = 8 AND length(k2.killed_at) > 8 \
               AND length({ledger}.timestamp) > 8 \
               AND {ledger}.timestamp >= k2.killed_at \
               AND {ledger}.timestamp <= datetime(k2.killed_at, '+30 minutes'))) \
         )"
    )
}

/// Death-veto window predicate (sole owner of the death match rule).
///
/// A lootless kill followed by a same-identity player death within 5 minutes
/// was never looted, so it must not dilute denominators. The callers AND
/// this with the join's NOT EXISTS, so looted kills are never vetoed (loot
/// proves the corpse was reached — where the join can see the loot, i.e.
/// dated kills per the #363 premise). Forward-only: a death before the kill
/// never vetoes.
///
/// Family-aware, mirroring the #363 evening time-only fix shape: the two
/// arms are independent disjuncts so neither family's shape leaks into the
/// other's comparison. The full arm fires only when both stamps carry a
/// date (`length > 8`); both sides normalize through `datetime()` (identity
/// on contract rows, so byte-identical to the old space-format predicate
/// for space/space rows) which additionally maps T-family deaths onto the
/// contract. The time arm fires only for time-only kills (`length = 8`,
/// Player.log era, date unrecoverable): the death's time-of-day — whatever
/// family the death arrived in — falls in the kill's 5-minute time-of-day
/// window. Accepted limits (documented, not silent): a dateless death never
/// vetoes a dated kill (no ordering without a date — the kill counts), and
/// midnight wraparound (kill 23:58, death 00:02) misses in the time arm
/// while full-date rows order correctly in the full arm. Over-vetoing one
/// denominator row still beats counting an unlootable kill.
///
/// `kill`/`death` are the SQL aliases at the call site. Both veto call sites
/// (`mine_total_kills`, `search_database_enemies`) build their match from
/// this, so the call sites cannot drift.
fn death_veto_window_on(kill: &str, death: &str) -> String {
    format!(
        "((length({kill}.killed_at) > 8 AND length({death}.died_at) > 8 \
         AND datetime({death}.died_at) >= datetime({kill}.killed_at) \
         AND datetime({death}.died_at) <= datetime({kill}.killed_at, '+5 minutes')) \
         OR (length({kill}.killed_at) = 8 \
         AND time({death}.died_at) >= time({kill}.killed_at) \
         AND time({death}.died_at) <= time({kill}.killed_at, '+5 minutes')))"
    )
}

/// Player's own kill count for drop-rate denominators. Excludes the
/// died-before-looting shape: a lootless kill followed by a recorded player
/// death within 5 minutes (live: City Slime #488970 killed 17:08:21, player
/// died 17:08:22, no receipt) — the player never got to loot, so it must not
/// dilute the denominator. Looted kills are never vetoed (loot proves the
/// corpse was reached). Legacy rows with no character keep old behavior.
/// Forward-only on purpose: a death *before* the kill means the player rezzed
/// and killed afterwards, so a later lootless kill is a real denominator row.
/// Family-aware window (see `death_veto_window_on`): time-only kills match
/// deaths by time-of-day across families; full rows compare exact stamps
/// with T-family deaths normalized. A dateless death never vetoes a dated
/// kill; midnight wraparound misses on dateless rows — both accepted, the
/// kill counts (denominator-only skew, never a wrong attribution).
/// Residual skew (an unrelated death inside the window over-vetoing a
/// genuinely unlooted kill) is accepted — the window covers loot lag, and
/// over-vetoing one denominator row beats counting an unlootable kill.
fn mine_total_kills<C: DbRead + ?Sized>(
    conn: &C,
    enemy_name: &str,
    zf: &ZoneFilter,
    lf: &LoadoutFilter,
) -> Result<i64, String> {
    let join_on = kill_receipt_join_on("k", "it");
    let veto_on = death_veto_window_on("k", "d");
    let sql = format!(
        "SELECT COUNT(*) FROM enemy_kills k WHERE k.enemy_name = ?{zf}
         AND NOT EXISTS (
            SELECT 1 FROM character_deaths d
             WHERE d.character_name = k.character_name AND d.server_name = k.server_name
               AND {veto_on}
               AND NOT EXISTS (SELECT 1 FROM item_transactions it WHERE {join_on})
         ){lf}",
        zf = zf.sql("k.zone"),
        lf = lf.sql("k.combat_skills")
    );
    let binds = drop_binds(enemy_name, zf, lf);
    conn.query_row(&sql, rusqlite::params_from_iter(binds.iter()), |row| {
        row.get(0)
    })
    .map_err(|e| format!("Kill count query failed: {e}"))
}

fn imported_total_kills<C: DbRead + ?Sized>(
    conn: &C,
    enemy_name: &str,
    zf: &ZoneFilter,
    lf: &LoadoutFilter,
) -> Result<i64, String> {
    let sql = format!(
        "SELECT COALESCE(SUM(total_kills), 0) FROM imported_enemy_kills_agg WHERE enemy_name = ?{}{}",
        zf.sql("zone"),
        lf.sql("combat_skills")
    );
    let binds = drop_binds(enemy_name, zf, lf);
    conn.query_row(&sql, rusqlite::params_from_iter(binds.iter()), |row| {
        row.get(0)
    })
    .map_err(|e| format!("Imported kill count query failed: {e}"))
}

fn mine_loot_rows<C: DbRead + ?Sized>(
    conn: &C,
    enemy_name: &str,
    zf: &ZoneFilter,
    lf: &LoadoutFilter,
) -> Result<Vec<(String, i64, i64)>, String> {
    let join_on = kill_receipt_join_on("k", "it");
    let sql = format!(
        "SELECT it.item_name, SUM(it.quantity), COUNT(DISTINCT k.id)
         FROM enemy_kills k
         JOIN item_transactions it ON {join_on}
         WHERE k.enemy_name = ?{}{}
         GROUP BY it.item_name",
        zf.sql("k.zone"),
        lf.sql("k.combat_skills")
    );
    let binds = drop_binds(enemy_name, zf, lf);
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("Loot query failed: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| format!("Loot query failed: {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("Loot row error: {e}"))?);
    }
    Ok(out)
}

fn imported_loot_rows<C: DbRead + ?Sized>(
    conn: &C,
    enemy_name: &str,
    zf: &ZoneFilter,
    lf: &LoadoutFilter,
) -> Result<Vec<(String, i64, i64)>, String> {
    let sql = format!(
        "SELECT item_name, SUM(total_quantity), SUM(times_dropped)
         FROM imported_enemy_kill_loot_agg
         WHERE enemy_name = ?{}{}
         GROUP BY item_name",
        zf.sql("zone"),
        lf.sql("combat_skills")
    );
    let binds = drop_binds(enemy_name, zf, lf);
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("Imported loot query failed: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| format!("Imported loot query failed: {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("Imported loot row error: {e}"))?);
    }
    Ok(out)
}

fn combine_loot_rows(
    mine: Vec<(String, i64, i64)>,
    imported: Vec<(String, i64, i64)>,
) -> Vec<(String, i64, i64)> {
    let mut combined: HashMap<String, (i64, i64)> = HashMap::new();
    for (item, qty, dropped) in mine.into_iter().chain(imported) {
        let entry = combined.entry(item).or_insert((0, 0));
        entry.0 += qty;
        entry.1 += dropped;
    }
    combined
        .into_iter()
        .map(|(item, (qty, dropped))| (item, qty, dropped))
        .collect()
}

/// Record a player-landed FATALITY as a kill row. Rescan-safe: the same
/// (character, server, entity, killed_at) line replays to the existing row.
/// Returns the new row's id, or `None` when the row already existed — callers
/// gate domains/events on `Some` so replays stay silent.
#[allow(clippy::too_many_arguments)]
pub fn record_enemy_kill(
    conn: &rusqlite::Connection,
    character: &str,
    server: &str,
    enemy_name: &str,
    enemy_entity_id: &str,
    killing_ability: &str,
    health_damage: i64,
    armor_damage: i64,
    zone: Option<&str>,
    killed_at: &str,
) -> Result<Option<i64>, String> {
    // Contract: persist space-format naive UTC. The live chat pipeline already
    // stamps it, but RFC3339 callers normalize here so the stored row
    // and the NOT-EXISTS dedup key share one shape (migration v98 backfills
    // the stored T-family rows; time-only passes through — see the window
    // predicates below).
    let killed_at_norm = normalize_contract_ts(killed_at);
    let killed_at: &str = &killed_at_norm;
    let inserted = conn
        .execute(
            "INSERT INTO enemy_kills
                (enemy_name, enemy_entity_id, killing_ability, health_damage, armor_damage,
                 killed_at, character_name, server_name, zone)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9
             WHERE NOT EXISTS (
                SELECT 1 FROM enemy_kills
                 WHERE character_name = ?7 AND server_name = ?8
                   AND enemy_entity_id = ?2 AND killed_at = ?6
             )",
            // combat_skills stays NULL: loadout tracking has no source in the
            // chat pipeline (zero combat_skills references in
            // chat_status_dispatch.rs), so we never fabricate a value here.
            rusqlite::params![
                enemy_name,
                enemy_entity_id,
                killing_ability,
                health_damage,
                armor_damage,
                killed_at,
                character,
                server,
                zone
            ],
        )
        .map_err(|e| format!("Failed to record enemy kill: {e}"))?;
    if inserted == 0 {
        // Rescan replay: the row already exists. Late receipts need no heal —
        // the read-time join matches them on the next query.
        return Ok(None);
    }
    let kill_id = conn
        .query_row(
            "SELECT id FROM enemy_kills
              WHERE character_name = ?1 AND server_name = ?2
                AND enemy_entity_id = ?3 AND killed_at = ?4",
            rusqlite::params![character, server, enemy_entity_id, killed_at],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|e| format!("Failed to read back kill id: {e}"))?;
    // Receipts that arrived before this FATALITY (newest-first scans) need
    // no backlink: the read-time join matches them on the next query.
    Ok(Some(kill_id))
}

/// All-time kill/loot stats for a monster. `zone` scopes the stats by area:
/// absent/null = all zones combined, "" = the unknown-zone bucket (kills recorded
/// before zone capture), otherwise a specific area key.
#[tauri::command]
pub fn get_enemy_kill_stats(
    db: State<'_, DbPool>,
    enemy_name: String,
    scope: String,
    zone: Option<String>,
    combat_skills: Option<String>,
) -> Result<EnemyKillStats, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let zf = ZoneFilter::from_opt(zone.as_deref());
    let lf = LoadoutFilter::from_opt(combat_skills.as_deref());

    let total_kills = match scope.as_str() {
        "mine" => mine_total_kills(&*tx, &enemy_name, &zf, &lf)?,
        "imported" => imported_total_kills(&*tx, &enemy_name, &zf, &lf)?,
        _ => {
            mine_total_kills(&*tx, &enemy_name, &zf, &lf)?
                + imported_total_kills(&*tx, &enemy_name, &zf, &lf)?
        }
    };

    if total_kills == 0 {
        return Ok(EnemyKillStats {
            enemy_name,
            total_kills: 0,
            loot: Vec::new(),
        });
    }

    let loot_rows = match scope.as_str() {
        "mine" => mine_loot_rows(&*tx, &enemy_name, &zf, &lf)?,
        "imported" => imported_loot_rows(&*tx, &enemy_name, &zf, &lf)?,
        _ => combine_loot_rows(
            mine_loot_rows(&*tx, &enemy_name, &zf, &lf)?,
            imported_loot_rows(&*tx, &enemy_name, &zf, &lf)?,
        ),
    };

    let mut loot: Vec<EnemyLootDrop> = loot_rows
        .into_iter()
        .map(|(item_name, total_quantity, times_dropped)| EnemyLootDrop {
            item_name,
            total_quantity,
            times_dropped,
            drop_rate: times_dropped as f64 / total_kills as f64,
        })
        .collect();
    loot.sort_by(|a, b| {
        b.times_dropped
            .cmp(&a.times_dropped)
            .then(b.total_quantity.cmp(&a.total_quantity))
    });

    Ok(EnemyKillStats {
        enemy_name,
        total_kills,
        loot,
    })
}

// ── Combat session summary (read-only live-session loot attribution) ────────

/// One loot item attributed to at least one session kill through the shared
/// `kill_receipt_join_on` rule.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CombatSessionAttributedLoot {
    pub item_name: String,
    #[specta(type = u32)]
    pub quantity: i64,
    /// Number of loot receipts attributed to session kills.
    #[specta(type = u32)]
    pub receipts: i64,
    /// Number of distinct session kills this item was attributed to.
    #[specta(type = u32)]
    pub kills: i64,
}

/// A loot receipt inside the session window that attributes to no session kill
/// (NULL/mismatched corpse entity, group kill without FATALITY, or a receipt
/// whose covering kill predates the session). Never folded into a kill.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CombatSessionUnattributedReceipt {
    pub item_name: String,
    #[specta(type = u32)]
    pub quantity: i64,
    #[specta(type = u32)]
    pub receipts: i64,
}

/// A session kill with no attributed loot receipt and no player-death veto.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CombatSessionLootlessKill {
    pub enemy_name: String,
    pub killed_at: String,
}

/// Read-only live-session combat summary over existing rows.
///
/// Buckets are disjoint and never fabricate attribution:
/// - `attributed_loot` — `context = 'loot' AND quantity > 0` receipts in
///   `[start_ts, end_ts]` joined to a session kill by `kill_receipt_join_on`.
/// - `unattributed_receipts` — same receipts that join no session kill.
/// - `lootless_kills` / `kills_without_loot` — session kills with no attributed
///   receipt and no forward 5-minute same-identity player-death veto
///   (`death_veto_window_on`). Vetoed kills are counted in `vetoed_kills`.
///
/// `total_kills = kills_with_loot + kills_without_loot + vetoed_kills`.
/// Group kills emit no kill row and remain outside the denominator; the
/// `enemy_kill_loot` link table is gone (v99) and is not resurrected.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CombatSessionSummary {
    #[specta(type = u32)]
    pub total_kills: i64,
    #[specta(type = u32)]
    pub kills_with_loot: i64,
    #[specta(type = u32)]
    pub kills_without_loot: i64,
    #[specta(type = u32)]
    pub vetoed_kills: i64,
    pub attributed_loot: Vec<CombatSessionAttributedLoot>,
    pub unattributed_receipts: Vec<CombatSessionUnattributedReceipt>,
    /// Lootless session kills not vetoed by a player death, newest first.
    pub lootless_kills: Vec<CombatSessionLootlessKill>,
}

fn empty_combat_session_summary() -> CombatSessionSummary {
    CombatSessionSummary {
        total_kills: 0,
        kills_with_loot: 0,
        kills_without_loot: 0,
        vetoed_kills: 0,
        attributed_loot: Vec::new(),
        unattributed_receipts: Vec::new(),
        lootless_kills: Vec::new(),
    }
}

/// Shared attributed-loot SELECT SQL for `combat_session_summary_impl` and the
/// covering-index plan pin test; both call this so edits cannot drift.
fn combat_session_attributed_loot_sql() -> String {
    let join_on = kill_receipt_join_on("k", "it");
    // CROSS JOIN forces the kill-driven plan (same shape as search_database_enemies)
    // so the covering index idx_item_tx_kill_join is sought per session kill
    // instead of scanning the item ledger.
    format!(
        "SELECT it.item_name, SUM(it.quantity), COUNT(*), COUNT(DISTINCT k.id)
         FROM enemy_kills k
         CROSS JOIN item_transactions it ON {join_on}
         WHERE k.character_name = ?1 AND k.server_name = ?2
           AND k.killed_at >= ?3 AND k.killed_at <= ?4
           AND it.timestamp >= ?3 AND it.timestamp <= ?4
           AND it.context = 'loot' AND it.quantity > 0
         GROUP BY it.item_name
         ORDER BY SUM(it.quantity) DESC, it.item_name ASC"
    )
}

/// Full scan of one character+server session window. All reads run in one
/// deferred snapshot transaction so the counts and lists agree on one revision.
fn combat_session_summary_impl<C: DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
    start_ts: &str,
    end_ts: &str,
) -> Result<CombatSessionSummary, String> {
    if start_ts.is_empty() || end_ts.is_empty() {
        return Err("start_ts and end_ts are required (space-format naive UTC)".to_string());
    }
    if character_name.is_empty() || server_name.is_empty() {
        return Err("character_name and server_name are required".to_string());
    }
    if start_ts > end_ts {
        return Ok(empty_combat_session_summary());
    }

    let tx = conn
        .transaction()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let snapshot: &rusqlite::Connection = &tx;

    let total_kills: i64 = snapshot
        .query_row(
            "SELECT COUNT(*) FROM enemy_kills k
             WHERE k.character_name = ?1 AND k.server_name = ?2
               AND k.killed_at >= ?3 AND k.killed_at <= ?4",
            rusqlite::params![character_name, server_name, start_ts, end_ts],
            |row| row.get(0),
        )
        .map_err(|e| format!("Failed to count session kills: {e}"))?;

    let attributed_sql = combat_session_attributed_loot_sql();
    let join_on = kill_receipt_join_on("k", "it");
    let mut attributed_stmt = snapshot
        .prepare(&attributed_sql)
        .map_err(|e| format!("Failed to prepare session loot query: {e}"))?;
    let attributed_loot = attributed_stmt
        .query_map(
            rusqlite::params![character_name, server_name, start_ts, end_ts],
            |row| {
                Ok(CombatSessionAttributedLoot {
                    item_name: row.get(0)?,
                    quantity: row.get(1)?,
                    receipts: row.get(2)?,
                    kills: row.get(3)?,
                })
            },
        )
        .map_err(|e| format!("Failed to query session loot: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read session loot: {e}"))?;

    // Unattributed = loot receipts in the session/identity with no matching
    // session kill. A receipt that matches a kill outside the session window is
    // still unattributed here (the join requires a session kill).
    let unattributed_sql = format!(
        "SELECT it.item_name, SUM(it.quantity), COUNT(*)
         FROM item_transactions it
         WHERE it.character_name = ?1 AND it.server_name = ?2
           AND it.timestamp >= ?3 AND it.timestamp <= ?4
           AND it.context = 'loot' AND it.quantity > 0
           AND NOT EXISTS (
             SELECT 1 FROM enemy_kills k
              WHERE k.character_name = ?1 AND k.server_name = ?2
                AND k.killed_at >= ?3 AND k.killed_at <= ?4
                AND {join_on}
           )
         GROUP BY it.item_name
         ORDER BY SUM(it.quantity) DESC, it.item_name ASC"
    );
    let mut unattributed_stmt = snapshot
        .prepare(&unattributed_sql)
        .map_err(|e| format!("Failed to prepare unattributed loot query: {e}"))?;
    let unattributed_receipts = unattributed_stmt
        .query_map(
            rusqlite::params![character_name, server_name, start_ts, end_ts],
            |row| {
                Ok(CombatSessionUnattributedReceipt {
                    item_name: row.get(0)?,
                    quantity: row.get(1)?,
                    receipts: row.get(2)?,
                })
            },
        )
        .map_err(|e| format!("Failed to query unattributed loot: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read unattributed loot: {e}"))?;

    let kills_with_loot: i64 = snapshot
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM enemy_kills k
                 WHERE k.character_name = ?1 AND k.server_name = ?2
                   AND k.killed_at >= ?3 AND k.killed_at <= ?4
                   AND EXISTS (
                     SELECT 1 FROM item_transactions it
                      WHERE {join_on}
                        AND it.timestamp >= ?3 AND it.timestamp <= ?4
                        AND it.context = 'loot' AND it.quantity > 0
                   )"
            ),
            rusqlite::params![character_name, server_name, start_ts, end_ts],
            |row| row.get(0),
        )
        .map_err(|e| format!("Failed to count looted session kills: {e}"))?;

    let veto_on = death_veto_window_on("k", "d");
    let lootless_sql = format!(
        "SELECT k.enemy_name, k.killed_at,
                EXISTS (
                  SELECT 1 FROM character_deaths d
                   WHERE d.character_name = k.character_name
                     AND d.server_name = k.server_name
                     AND {veto_on}
                )
         FROM enemy_kills k
         WHERE k.character_name = ?1 AND k.server_name = ?2
           AND k.killed_at >= ?3 AND k.killed_at <= ?4
           AND NOT EXISTS (
             SELECT 1 FROM item_transactions it
              WHERE {join_on}
                AND it.timestamp >= ?3 AND it.timestamp <= ?4
                AND it.context = 'loot' AND it.quantity > 0
           )
         ORDER BY k.killed_at DESC, k.id DESC"
    );
    let mut lootless_stmt = snapshot
        .prepare(&lootless_sql)
        .map_err(|e| format!("Failed to prepare lootless kills query: {e}"))?;
    let lootless_rows = lootless_stmt
        .query_map(
            rusqlite::params![character_name, server_name, start_ts, end_ts],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .map_err(|e| format!("Failed to query lootless kills: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read lootless kills: {e}"))?;
    let mut vetoed_kills = 0i64;
    let mut lootless_kills = Vec::new();
    for (enemy_name, killed_at, vetoed) in lootless_rows {
        if vetoed != 0 {
            vetoed_kills += 1;
        } else {
            lootless_kills.push(CombatSessionLootlessKill {
                enemy_name,
                killed_at,
            });
        }
    }
    let kills_without_loot = lootless_kills.len() as i64;

    Ok(CombatSessionSummary {
        total_kills,
        kills_with_loot,
        kills_without_loot,
        vetoed_kills,
        attributed_loot,
        unattributed_receipts,
        lootless_kills,
    })
}

/// Read-only live-session summary: attributed loot, unattributed receipts, and
/// session kills with nothing attributed. No writes and no new tables; scoped
/// strictly to `character_name` + `server_name` over the inclusive UTC window
/// `[start_ts, end_ts]`. Inverted windows return an empty summary; empty bounds
/// or identity are errors.
#[tauri::command]
pub fn get_combat_session_summary(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    start_ts: String,
    end_ts: String,
) -> Result<CombatSessionSummary, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    combat_session_summary_impl(&conn, &character_name, &server_name, &start_ts, &end_ts)
}

/// One boss-candidate kill row for timer persistence. The SQL pre-filter is
/// intentionally coarse — it mirrors the frontend `isBossLike` heuristic
/// (`farmingStore.ts`: Boss/Elite/Named prefix or health+armor >= 8000).
/// Rows the pre-filter drops never reach the frontend, so keep it wider
/// than the heuristic, never narrower; the damage arm and `LIKE` patterns
/// above are the wide side. (`LIKE` is ASCII case-insensitive; exact-short
/// names like `Boss` with no trailing space fall through to the damage arm.)
#[derive(Serialize, specta::Type)]
pub struct BossKillRow {
    pub enemy_name: String,
    pub killed_at: String,
    #[specta(type = u32)]
    pub health_damage: i64,
    #[specta(type = u32)]
    pub armor_damage: i64,
}

/// Boss-candidate kill timestamps for the named character/server, oldest
/// first. Legacy rows with NULL identity stay visible to every character
/// via the OR-NULL predicate; null identity means no filter (global view).
fn boss_kill_times<C: DbRead + ?Sized>(
    conn: &C,
    character_name: Option<&str>,
    server_name: Option<&str>,
) -> Result<Vec<BossKillRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT enemy_name, killed_at, health_damage, armor_damage FROM enemy_kills
             WHERE (?1 IS NULL OR character_name IS NULL OR character_name = ?1)
               AND (?2 IS NULL OR server_name IS NULL OR server_name = ?2)
               AND (enemy_name LIKE 'Boss %' OR enemy_name LIKE 'Elite %' OR enemy_name LIKE 'Named %'
                    OR (health_damage + armor_damage) >= 8000)
             ORDER BY enemy_name, killed_at",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![character_name, server_name], |row| {
            Ok(BossKillRow {
                enemy_name: row.get(0)?,
                killed_at: row.get(1)?,
                health_damage: row.get(2)?,
                armor_damage: row.get(3)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Query failed: {e}"))
}

#[tauri::command]
pub fn get_boss_kill_times(
    db: State<'_, DbPool>,
    character_name: Option<String>,
    server_name: Option<String>,
) -> Result<Vec<BossKillRow>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    boss_kill_times(&conn, character_name.as_deref(), server_name.as_deref())
}

#[derive(Serialize, specta::Type)]
pub struct ItemDropSource {
    pub enemy_name: String,
    /// Area key the kills happened in (null = unknown zone). Drop rates are
    /// per (enemy, zone), so the same monster in two zones is two sources.
    pub zone: Option<String>,
    #[specta(type = u32)]
    pub total_kills: i64,
    #[specta(type = u32)]
    pub times_dropped: i64,
    #[specta(type = u32)]
    pub total_quantity: i64,
    pub drop_rate: f64,
}

/// Given an item name (display or internal), find all (enemy, zone) sources that
/// have dropped it and their per-zone drop rates.
#[tauri::command]
pub fn get_item_drop_sources(
    db: State<'_, DbPool>,
    item_name: String,
    internal_name: Option<String>,
    scope: String,
    combat_skills: Option<String>,
) -> Result<Vec<ItemDropSource>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let lf = LoadoutFilter::from_opt(combat_skills.as_deref());

    // (enemy_name, zone) -> (times_dropped, total_qty)
    let mut per_source: HashMap<(String, Option<String>), (i64, i64)> = HashMap::new();

    // item_name + internal_name binds (internal NULL → never matches the 2nd `?`).
    let item_binds = || -> Vec<rusqlite::types::Value> {
        let mut b = vec![
            rusqlite::types::Value::Text(item_name.clone()),
            match &internal_name {
                Some(s) => rusqlite::types::Value::Text(s.clone()),
                None => rusqlite::types::Value::Null,
            },
        ];
        if let Some(lb) = lf.bind() {
            b.push(lb);
        }
        b
    };

    if scope == "mine" || scope == "combined" {
        let join_on = kill_receipt_join_on("k", "it");
        let sql = format!(
            "SELECT k.enemy_name, k.zone, COUNT(DISTINCT k.id), SUM(it.quantity)
             FROM enemy_kills k
             JOIN item_transactions it ON {join_on}
             WHERE (it.item_name = ? OR it.item_name = ?){}
             GROUP BY k.enemy_name, k.zone",
            lf.sql("k.combat_skills")
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare drop source query: {e}"))?;
        let binds = item_binds();
        let rows = stmt
            .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| format!("Drop source query failed: {e}"))?;
        for row in rows {
            let (enemy_name, zone, times_dropped, qty) =
                row.map_err(|e| format!("Drop source row error: {e}"))?;
            let entry = per_source.entry((enemy_name, zone)).or_insert((0, 0));
            entry.0 += times_dropped;
            entry.1 += qty;
        }
    }

    if scope == "imported" || scope == "combined" {
        let sql = format!(
            "SELECT enemy_name, zone, SUM(times_dropped), SUM(total_quantity)
             FROM imported_enemy_kill_loot_agg
             WHERE (item_name = ? OR item_name = ?){}
             GROUP BY enemy_name, zone",
            lf.sql("combat_skills")
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare imported drop source query: {e}"))?;
        let binds = item_binds();
        let rows = stmt
            .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| format!("Imported drop source query failed: {e}"))?;
        for row in rows {
            let (enemy_name, zone, times_dropped, qty) =
                row.map_err(|e| format!("Imported drop source row error: {e}"))?;
            let entry = per_source.entry((enemy_name, zone)).or_insert((0, 0));
            entry.0 += times_dropped;
            entry.1 += qty;
        }
    }

    let mut sources = Vec::new();
    for ((enemy_name, zone), (times_dropped, total_quantity)) in per_source {
        let zf = ZoneFilter::from_stored(zone.clone());
        let total_kills = match scope.as_str() {
            "mine" => mine_total_kills(&conn, &enemy_name, &zf, &lf)?,
            "imported" => imported_total_kills(&conn, &enemy_name, &zf, &lf)?,
            _ => {
                mine_total_kills(&conn, &enemy_name, &zf, &lf)?
                    + imported_total_kills(&conn, &enemy_name, &zf, &lf)?
            }
        };
        sources.push(ItemDropSource {
            enemy_name,
            zone,
            total_kills,
            times_dropped,
            total_quantity,
            drop_rate: if total_kills > 0 {
                times_dropped as f64 / total_kills as f64
            } else {
                0.0
            },
        });
    }
    sources.sort_by(|a, b| {
        b.times_dropped
            .cmp(&a.times_dropped)
            .then(b.total_quantity.cmp(&a.total_quantity))
    });

    Ok(sources)
}

// ── Search (Database tab) ───────────────────────────────────────────────────

#[derive(Serialize, specta::Type)]
pub struct EnemySearchResult {
    pub enemy_name: String,
    /// Area key these stats are for (null = unknown zone). One result per
    /// (monster, zone) — the same monster in two zones is two rows.
    pub zone: Option<String>,
    #[specta(type = u32)]
    pub total_kills: i64,
    #[specta(type = u32)]
    pub distinct_loot_items: i64,
}

#[derive(Serialize, specta::Type)]
pub struct ItemSearchResult {
    pub item_name: String,
    #[specta(type = u32)]
    pub total_quantity: i64,
    #[specta(type = u32)]
    pub distinct_enemies: i64,
}

#[derive(Serialize, specta::Type)]
pub struct HarvestSearchResult {
    pub item_name: String,
    #[specta(type = u32)]
    pub total_quantity: i64,
    /// Distinct corpse types this item was harvested from.
    #[specta(type = u32)]
    pub distinct_corpses: i64,
    /// How many harvest pulls yielded this item.
    #[specta(type = u32)]
    pub total_extracts: i64,
}

/// List/search enemies in the drop-rate database. An empty `query` returns every
/// enemy in the selected scope (the Database tab loads the full list up front and
/// filters client-side); a non-empty `query` does a case-insensitive substring
/// match. `limit` is optional — `None` returns all rows. Aggregates are computed
/// set-based in a handful of grouped queries rather than per-enemy.
#[tauri::command]
pub fn search_database_enemies(
    db: State<'_, DbPool>,
    query: String,
    scope: String,
    limit: Option<usize>,
    combat_skills: Option<String>,
) -> Result<Vec<EnemySearchResult>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let lf = LoadoutFilter::from_opt(combat_skills.as_deref());
    let lf_binds = || -> Vec<rusqlite::types::Value> { lf.bind().into_iter().collect() };

    // (enemy_name, zone) -> (total_kills, set of distinct loot item names)
    type EnemyAgg = HashMap<(String, Option<String>), (i64, std::collections::HashSet<String>)>;
    let mut agg: EnemyAgg = HashMap::new();

    if scope == "mine" || scope == "combined" {
        // Same died-before-looting veto as `mine_total_kills`
        // (see `death_veto_window_on`): lootless kills followed by a player
        // death within 5 minutes never got looted, so they must not inflate
        // these totals either.
        let join_on = kill_receipt_join_on("k", "it");
        let veto_on = death_veto_window_on("k", "d");
        let sql = format!(
            "SELECT enemy_name, zone, COUNT(*) FROM enemy_kills k WHERE NOT EXISTS (
                SELECT 1 FROM character_deaths d
                 WHERE d.character_name = k.character_name AND d.server_name = k.server_name
                   AND {veto_on}
                   AND NOT EXISTS (SELECT 1 FROM item_transactions it WHERE {join_on})
            ){} GROUP BY enemy_name, zone",
            lf.sql("k.combat_skills"),
        );
        let mut kill_stmt = tx
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare query: {e}"))?;
        let rows = kill_stmt
            .query_map(rusqlite::params_from_iter(lf_binds().iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| format!("Query failed: {e}"))?;
        for row in rows {
            let (enemy_name, zone, kills) = row.map_err(|e| format!("Row error: {e}"))?;
            agg.entry((enemy_name, zone)).or_default().0 += kills;
        }

        // CROSS JOIN (not INNER): forces the kill-driven plan. The bare
        // JOIN lets the planner scan the ledger's item index for pre-grouped
        // rows (160k probes on a live ledger, ~200s measured) instead of
        // seeking per kill through idx_item_tx_kill_join (~instant).
        // SQLite never reorders CROSS JOIN inputs; the EXPLAIN pin below
        // locks this shape.
        let sql = format!(
            "SELECT DISTINCT k.enemy_name, k.zone, it.item_name
             FROM enemy_kills k CROSS JOIN item_transactions it ON {join_on}{}",
            lf.where_clause("k.combat_skills")
        );
        let mut loot_stmt = tx
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare loot query: {e}"))?;
        let rows = loot_stmt
            .query_map(rusqlite::params_from_iter(lf_binds().iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("Loot query failed: {e}"))?;
        for row in rows {
            let (enemy_name, zone, item_name) = row.map_err(|e| format!("Row error: {e}"))?;
            agg.entry((enemy_name, zone))
                .or_default()
                .1
                .insert(item_name);
        }
    }

    if scope == "imported" || scope == "combined" {
        let sql = format!(
            "SELECT enemy_name, zone, COALESCE(SUM(total_kills), 0) FROM imported_enemy_kills_agg{} GROUP BY enemy_name, zone",
            lf.where_clause("combat_skills")
        );
        let mut kill_stmt = tx
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare imported query: {e}"))?;
        let rows = kill_stmt
            .query_map(rusqlite::params_from_iter(lf_binds().iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| format!("Imported query failed: {e}"))?;
        for row in rows {
            let (enemy_name, zone, kills) = row.map_err(|e| format!("Row error: {e}"))?;
            agg.entry((enemy_name, zone)).or_default().0 += kills;
        }

        let sql = format!(
            "SELECT DISTINCT enemy_name, zone, item_name FROM imported_enemy_kill_loot_agg{}",
            lf.where_clause("combat_skills")
        );
        let mut loot_stmt = tx
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare imported loot query: {e}"))?;
        let rows = loot_stmt
            .query_map(rusqlite::params_from_iter(lf_binds().iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("Imported loot query failed: {e}"))?;
        for row in rows {
            let (enemy_name, zone, item_name) = row.map_err(|e| format!("Row error: {e}"))?;
            agg.entry((enemy_name, zone))
                .or_default()
                .1
                .insert(item_name);
        }
    }

    let needle = query.trim().to_lowercase();
    let mut results: Vec<EnemySearchResult> = agg
        .into_iter()
        .filter(|((enemy_name, _), _)| {
            needle.is_empty() || enemy_name.to_lowercase().contains(&needle)
        })
        .map(
            |((enemy_name, zone), (total_kills, loot_items))| EnemySearchResult {
                enemy_name,
                zone,
                total_kills,
                distinct_loot_items: loot_items.len() as i64,
            },
        )
        .collect();
    results.sort_by(|a, b| {
        b.total_kills
            .cmp(&a.total_kills)
            .then_with(|| {
                a.enemy_name
                    .to_lowercase()
                    .cmp(&b.enemy_name.to_lowercase())
            })
            .then_with(|| a.zone.cmp(&b.zone))
    });
    if let Some(lim) = limit {
        results.truncate(lim);
    }

    Ok(results)
}

/// List/search items in the drop-rate database. An empty `query` returns every
/// item in the selected scope; a non-empty `query` does a case-insensitive
/// substring match. `limit` is optional — `None` returns all rows.
#[tauri::command]
pub fn search_database_items(
    db: State<'_, DbPool>,
    query: String,
    scope: String,
    limit: Option<usize>,
    combat_skills: Option<String>,
) -> Result<Vec<ItemSearchResult>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let lf = LoadoutFilter::from_opt(combat_skills.as_deref());
    let lf_binds = || -> Vec<rusqlite::types::Value> { lf.bind().into_iter().collect() };

    // item_name -> (total_quantity, set of distinct (enemy, zone) sources)
    type ItemAgg = HashMap<String, (i64, std::collections::HashSet<(String, Option<String>)>)>;
    let mut agg: ItemAgg = HashMap::new();

    if scope == "mine" || scope == "combined" {
        // CROSS JOIN (not INNER): forces the kill-driven plan — same trap as
        // the enemies DISTINCT arm (~200s ledger scan measured on a live
        // ledger without it). SQLite never reorders CROSS JOIN inputs.
        let join_on = kill_receipt_join_on("k", "it");
        let sql = format!(
            "SELECT it.item_name, SUM(it.quantity), k.enemy_name, k.zone
             FROM enemy_kills k
             CROSS JOIN item_transactions it ON {join_on}{}
             GROUP BY it.item_name, k.enemy_name, k.zone",
            lf.where_clause("k.combat_skills")
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare query: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(lf_binds().iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|e| format!("Query failed: {e}"))?;
        for row in rows {
            let (item_name, qty, enemy_name, zone) = row.map_err(|e| format!("Row error: {e}"))?;
            let entry = agg.entry(item_name).or_default();
            entry.0 += qty;
            entry.1.insert((enemy_name, zone));
        }
    }

    if scope == "imported" || scope == "combined" {
        let sql = format!(
            "SELECT item_name, SUM(total_quantity), enemy_name, zone
             FROM imported_enemy_kill_loot_agg{}
             GROUP BY item_name, enemy_name, zone",
            lf.where_clause("combat_skills")
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("Failed to prepare imported query: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(lf_binds().iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|e| format!("Imported query failed: {e}"))?;
        for row in rows {
            let (item_name, qty, enemy_name, zone) = row.map_err(|e| format!("Row error: {e}"))?;
            let entry = agg.entry(item_name).or_default();
            entry.0 += qty;
            entry.1.insert((enemy_name, zone));
        }
    }

    let needle = query.trim().to_lowercase();
    let mut results: Vec<ItemSearchResult> = agg
        .into_iter()
        .filter(|(item_name, _)| needle.is_empty() || item_name.to_lowercase().contains(&needle))
        .map(|(item_name, (total_quantity, enemies))| ItemSearchResult {
            item_name,
            total_quantity,
            distinct_enemies: enemies.len() as i64,
        })
        .collect();
    results.sort_by(|a, b| {
        b.total_quantity
            .cmp(&a.total_quantity)
            .then_with(|| a.item_name.to_lowercase().cmp(&b.item_name.to_lowercase()))
    });
    if let Some(lim) = limit {
        results.truncate(lim);
    }

    Ok(results)
}

/// List/search harvested items (skinning/butchering yields from `corpse_extracts`).
/// An empty `query` returns everything harvested; a non-empty `query` does a
/// case-insensitive substring match. Local-only — extracts have no imported
/// counterpart, so there is no scope. `limit` is optional (`None` = all).
#[tauri::command]
pub fn search_database_harvested(
    db: State<'_, DbPool>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<HarvestSearchResult>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT item_name, SUM(quantity), COUNT(DISTINCT corpse_name), COUNT(*)
             FROM corpse_extracts
             GROUP BY item_name",
        )
        .map_err(|e| format!("Failed to prepare harvested query: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(HarvestSearchResult {
                item_name: row.get::<_, String>(0)?,
                total_quantity: row.get::<_, i64>(1)?,
                distinct_corpses: row.get::<_, i64>(2)?,
                total_extracts: row.get::<_, i64>(3)?,
            })
        })
        .map_err(|e| format!("Harvested query failed: {e}"))?;

    let needle = query.trim().to_lowercase();
    let mut results: Vec<HarvestSearchResult> = Vec::new();
    for row in rows {
        let row = row.map_err(|e| format!("Row error: {e}"))?;
        if needle.is_empty() || row.item_name.to_lowercase().contains(&needle) {
            results.push(row);
        }
    }
    results.sort_by(|a, b| {
        b.total_quantity
            .cmp(&a.total_quantity)
            .then_with(|| a.item_name.to_lowercase().cmp(&b.item_name.to_lowercase()))
    });
    if let Some(lim) = limit {
        results.truncate(lim);
    }

    Ok(results)
}

// ── Import / Export (community drop-rate sharing) ──────────────────────────

#[derive(Serialize, Deserialize)]
struct ExportedLoot {
    item_name: String,
    total_quantity: i64,
    times_dropped: i64,
}

#[derive(Serialize, Deserialize)]
struct ExportedEnemy {
    enemy_name: String,
    /// Area key (None = unknown zone). The same monster name in two zones is two
    /// `ExportedEnemy` entries. `#[serde(default)]` lets legacy JSON (no zone)
    /// deserialize as None.
    #[serde(default)]
    zone: Option<String>,
    total_kills: i64,
    loot: Vec<ExportedLoot>,
}

/// Legacy JSON export format, still accepted on import for backward
/// compatibility. `format_version`/`exported_at` are only consumed by serde
/// during deserialization (never read directly).
#[derive(Deserialize)]
#[allow(dead_code)]
struct ExportBundle {
    format_version: u32,
    exported_at: String,
    enemies: Vec<ExportedEnemy>,
}

/// True if `path` names a SQLite database by extension (.db / .sqlite / .sqlite3).
/// Drives the export writer choice; the file is one we create, so its extension is
/// the user's intent. (Import detects SQLite by file header instead — see
/// `file_is_sqlite` — since an imported file's extension can't be trusted.)
fn is_sqlite_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("db")
                || e.eq_ignore_ascii_case("sqlite")
                || e.eq_ignore_ascii_case("sqlite3")
        })
        .unwrap_or(false)
}

/// Build the (enemy, zone) → aggregate counts the player has personally observed
/// (never previously imported data), shared by every export writer. Loot is sorted
/// most-dropped-first for readability. Sums across loadouts (per enemy + zone); the
/// loadout dimension is a live query-time filter, not part of a shared export. No
/// character, server, or timestamp data is included — only aggregate counts.
fn collect_export_enemies<C: DbRead + ?Sized>(conn: &C) -> Result<Vec<ExportedEnemy>, String> {
    let mut pair_stmt = conn
        .prepare("SELECT DISTINCT enemy_name, zone FROM enemy_kills ORDER BY enemy_name, zone")
        .map_err(|e| format!("Failed to prepare query: {e}"))?;
    let pairs: Vec<(String, Option<String>)> = pair_stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|e| format!("Query failed: {e}"))?
        .filter_map(|r| r.ok())
        .collect();

    let lf = LoadoutFilter::All;
    let mut enemies = Vec::with_capacity(pairs.len());
    for (enemy_name, zone) in pairs {
        let zf = ZoneFilter::from_stored(zone.clone());
        let total_kills = mine_total_kills(conn, &enemy_name, &zf, &lf)?;
        let mut loot = mine_loot_rows(conn, &enemy_name, &zf, &lf)?;
        // Most-dropped first for readability.
        loot.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
        enemies.push(ExportedEnemy {
            enemy_name,
            zone,
            total_kills,
            loot: loot
                .into_iter()
                .map(|(item_name, total_quantity, times_dropped)| ExportedLoot {
                    item_name,
                    total_quantity,
                    times_dropped,
                })
                .collect(),
        });
    }
    Ok(enemies)
}

/// Write the aggregated drop data as CSV — the spreadsheet-friendly share format.
/// One row per (enemy, zone, looted item); an (enemy, zone) with kills but no
/// recorded loot gets one row with empty item columns so its kill count (the
/// drop-rate denominator) is preserved. The `zone` column is the internal area key
/// (empty = unknown zone). A derived `drop_rate` column (times_dropped /
/// total_kills, 0–1) is included for easy viewing and ignored on re-import. Opens
/// cleanly in a spreadsheet and lets others build/import libraries with the same
/// columns.
fn write_csv_export(path: &str, enemies: &[ExportedEnemy]) -> Result<(), String> {
    let mut wtr = csv::WriterBuilder::new().from_writer(Vec::new());
    wtr.write_record([
        "enemy_name",
        "zone",
        "total_kills",
        "item_name",
        "total_quantity",
        "times_dropped",
        "drop_rate",
    ])
    .map_err(|e| format!("Failed to write CSV header: {e}"))?;

    for enemy in enemies {
        let zone_str = enemy.zone.as_deref().unwrap_or("");
        if enemy.loot.is_empty() {
            wtr.write_record([
                enemy.enemy_name.as_str(),
                zone_str,
                &enemy.total_kills.to_string(),
                "",
                "",
                "",
                "",
            ])
            .map_err(|e| format!("Failed to write CSV row: {e}"))?;
            continue;
        }
        for loot in &enemy.loot {
            let rate = if enemy.total_kills > 0 {
                loot.times_dropped as f64 / enemy.total_kills as f64
            } else {
                0.0
            };
            wtr.write_record([
                enemy.enemy_name.as_str(),
                zone_str,
                &enemy.total_kills.to_string(),
                &loot.item_name,
                &loot.total_quantity.to_string(),
                &loot.times_dropped.to_string(),
                &format!("{rate:.4}"),
            ])
            .map_err(|e| format!("Failed to write CSV row: {e}"))?;
        }
    }

    let data = wtr
        .into_inner()
        .map_err(|e| format!("Failed to finalize CSV: {e}"))?;
    fs::write(path, data).map_err(|e| format!("Failed to write file: {e}"))?;
    Ok(())
}

/// Write the aggregated drop data as a standalone SQLite database — a portable,
/// loss-free share format that round-trips back through import without the CSV's
/// empty-placeholder rows. Schema: `meta(key, value)` plus `enemies(enemy_name,
/// zone, total_kills)` and `loot(enemy_name, zone, item_name, total_quantity,
/// times_dropped)`, with `zone` left NULL for the unknown-zone bucket. Any existing
/// file at `path` is replaced — the save dialog already confirmed the overwrite, and
/// starting clean keeps a prior export's tables from lingering.
fn write_sqlite_export(path: &str, enemies: &[ExportedEnemy]) -> Result<(), String> {
    let _ = fs::remove_file(path);
    let conn = rusqlite::Connection::open(path)
        .map_err(|e| format!("Failed to create SQLite file: {e}"))?;
    conn.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE enemies (enemy_name TEXT NOT NULL, zone TEXT, total_kills INTEGER NOT NULL);
         CREATE TABLE loot (
             enemy_name TEXT NOT NULL, zone TEXT, item_name TEXT NOT NULL,
             total_quantity INTEGER NOT NULL, times_dropped INTEGER NOT NULL
         );",
    )
    .map_err(|e| format!("Failed to create SQLite schema: {e}"))?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES
            ('format', 'glogger-drop-rates'),
            ('format_version', '1'),
            ('exported_at', datetime('now'))",
        [],
    )
    .map_err(|e| format!("Failed to write export metadata: {e}"))?;

    let tx = conn
        .transaction()
        .map_err(|e| format!("Failed to start transaction: {e}"))?;
    {
        let mut enemy_stmt = tx
            .prepare("INSERT INTO enemies (enemy_name, zone, total_kills) VALUES (?1, ?2, ?3)")
            .map_err(|e| format!("Failed to prepare enemy insert: {e}"))?;
        let mut loot_stmt = tx
            .prepare(
                "INSERT INTO loot (enemy_name, zone, item_name, total_quantity, times_dropped)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(|e| format!("Failed to prepare loot insert: {e}"))?;
        for enemy in enemies {
            enemy_stmt
                .execute(rusqlite::params![
                    enemy.enemy_name,
                    enemy.zone,
                    enemy.total_kills
                ])
                .map_err(|e| format!("Failed to write enemy '{}': {e}", enemy.enemy_name))?;
            for loot in &enemy.loot {
                loot_stmt
                    .execute(rusqlite::params![
                        enemy.enemy_name,
                        enemy.zone,
                        loot.item_name,
                        loot.total_quantity,
                        loot.times_dropped
                    ])
                    .map_err(|e| format!("Failed to write loot row: {e}"))?;
            }
        }
    }
    tx.commit()
        .map_err(|e| format!("Failed to commit SQLite export: {e}"))?;
    Ok(())
}

/// Export the player's own personally-observed kills/loot (never previously
/// imported data) to `path`. The format follows `path`'s extension: a SQLite
/// database for `.db`/`.sqlite`/`.sqlite3` (see `write_sqlite_export`), otherwise
/// CSV (see `write_csv_export`). Returns the number of (enemy, zone) entries
/// written.
#[tauri::command]
pub fn export_kill_loot_database(db: State<'_, DbPool>, path: String) -> Result<usize, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let enemies = collect_export_enemies(&conn)?;
    if is_sqlite_path(&path) {
        write_sqlite_export(&path, &enemies)?;
    } else {
        write_csv_export(&path, &enemies)?;
    }
    Ok(enemies.len())
}

#[derive(Serialize, specta::Type)]
pub struct ImportSummary {
    pub source_label: String,
    #[specta(type = u32)]
    pub enemies_imported: usize,
    #[specta(type = u32)]
    pub loot_rows_imported: usize,
}

/// Parse an import file into a list of enemies. Accepts the CSV format produced
/// by `export_kill_loot_database` — and tolerates external spreadsheets sharing
/// those columns (header order independent, a few common aliases accepted) — plus
/// the legacy JSON bundle format for backward compatibility with older exports.
fn parse_drop_data(content: &str) -> Result<Vec<ExportedEnemy>, String> {
    // Strip a leading UTF-8 BOM (Excel adds one), which would otherwise break
    // both the JSON sniff and the first CSV header match.
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    // Legacy JSON bundle: older exports are a JSON object (`{ ... }`).
    if content.trim_start().starts_with('{') {
        let bundle: ExportBundle =
            serde_json::from_str(content).map_err(|e| format!("Failed to parse JSON file: {e}"))?;
        return Ok(bundle.enemies);
    }
    parse_csv_drop_data(content)
}

/// Parse a CSV into enemies, auto-detecting the layout:
/// - **Aggregated** (our own export, or any sheet with `total_kills` /
///   `total_quantity` / `times_dropped`): one row per (enemy, item) with
///   precomputed counts.
/// - **Raw loot-event log** (one row per looted item, with a per-corpse id column
///   like `enemy_id`): aggregated here — distinct corpse ids per enemy = kills,
///   distinct corpse ids that yielded an item = times_dropped, `Item_Amount`
///   summed = quantity. Lets people import their own raw collection logs even if
///   they never computed drop rates themselves.
fn parse_csv_drop_data(content: &str) -> Result<Vec<ExportedEnemy>, String> {
    let mut head_rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(content.as_bytes());
    let headers = head_rdr
        .headers()
        .map_err(|e| format!("Failed to read CSV header: {e}"))?
        .clone();
    let norm = |s: &str| s.trim().to_lowercase().replace(' ', "_");
    let has = |aliases: &[&str]| headers.iter().any(|h| aliases.contains(&norm(h).as_str()));

    let has_aggregate_cols = has(&[
        "total_kills",
        "kills",
        "total_quantity",
        "quantity",
        "qty",
        "times_dropped",
        "drops",
    ]);
    let has_corpse_id = has(&[
        "enemy_id",
        "enemy_entity_id",
        "corpse_id",
        "corpse_entity_id",
    ]);

    if has_corpse_id && !has_aggregate_cols {
        parse_csv_raw_events(content)
    } else {
        parse_csv_aggregated(content)
    }
}

/// Aggregate a raw per-loot-event CSV (one row per looted item). A per-corpse id
/// column (`enemy_id`/`corpse_id`) distinguishes individual kills: distinct corpse
/// ids per enemy = total_kills, distinct corpse ids that yielded an item =
/// times_dropped, summed item amounts = total_quantity. When an event-type column
/// is present (e.g. `log_event_description`), only rows whose value contains
/// "loot" are counted, so any non-loot rows don't inflate kill counts.
///
/// Note: corpses searched that dropped nothing won't appear in such a log, so the
/// kill denominator can be slightly low (drop rates a touch high) — an inherent
/// limit of loot-only logs, not this importer.
fn parse_csv_raw_events(content: &str) -> Result<Vec<ExportedEnemy>, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(content.as_bytes());

    let headers = rdr
        .headers()
        .map_err(|e| format!("Failed to read CSV header: {e}"))?
        .clone();
    let norm = |s: &str| s.trim().to_lowercase().replace(' ', "_");
    let find = |aliases: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| aliases.contains(&norm(h).as_str()))
    };

    let enemy_idx = find(&["enemy_name", "enemy", "monster", "monster_name"]).ok_or_else(|| {
        "CSV is missing an enemy column (expected a header like 'enemy_name').".to_string()
    })?;
    let corpse_idx = find(&[
        "enemy_id",
        "enemy_entity_id",
        "corpse_id",
        "corpse_entity_id",
    ])
    .ok_or_else(|| "CSV is missing a per-corpse id column (expected 'enemy_id').".to_string())?;
    // Prefer a display-name item column (first header match wins; e.g. "Item_Name"
    // comes before an internal "item_name" column).
    let item_idx = find(&["item_name", "item", "item_display_name"]);
    let qty_idx = find(&["item_amount", "amount", "total_quantity", "quantity", "qty"]);
    let event_idx = find(&[
        "log_event_description",
        "event",
        "event_description",
        "event_type",
    ]);
    let zone_idx = find(&[
        "zone",
        "area",
        "area_key",
        "zone_id",
        "zone_name",
        "zone_key",
    ]);

    let parse_qty = |s: &str| -> i64 {
        let t = s.trim().replace(',', "");
        if t.is_empty() {
            return 1;
        }
        let v = t
            .parse::<i64>()
            .ok()
            .or_else(|| t.parse::<f64>().ok().map(|f| f as i64))
            .unwrap_or(1);
        if v <= 0 { 1 } else { v }
    };

    use std::collections::{HashMap, HashSet};
    struct Acc {
        kills: HashSet<String>,
        items: HashMap<String, (i64, HashSet<String>)>,
        item_order: Vec<String>,
    }
    // Keyed by (enemy_name, zone) — drop rates are per zone.
    type Key = (String, Option<String>);
    let mut order: Vec<Key> = Vec::new();
    let mut map: HashMap<Key, Acc> = HashMap::new();

    for (i, result) in rdr.records().enumerate() {
        let rec = result.map_err(|e| format!("CSV parse error on row {}: {e}", i + 2))?;

        // Restrict to loot events when an event-type column exists.
        if let Some(ei) = event_idx
            && !rec.get(ei).unwrap_or("").to_lowercase().contains("loot")
        {
            continue;
        }

        let enemy = rec.get(enemy_idx).unwrap_or("").trim().to_string();
        let corpse = rec.get(corpse_idx).unwrap_or("").trim().to_string();
        if enemy.is_empty() || corpse.is_empty() {
            continue;
        }
        let zone = zone_idx
            .and_then(|z| rec.get(z))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let key = (enemy, zone);

        if !map.contains_key(&key) {
            order.push(key.clone());
            map.insert(
                key.clone(),
                Acc {
                    kills: HashSet::new(),
                    items: HashMap::new(),
                    item_order: Vec::new(),
                },
            );
        }
        let acc = map.get_mut(&key).unwrap();
        acc.kills.insert(corpse.clone());

        if let Some(ix) = item_idx {
            let item = rec.get(ix).unwrap_or("").trim().to_string();
            if !item.is_empty() {
                let qty = qty_idx
                    .map(|q| parse_qty(rec.get(q).unwrap_or("")))
                    .unwrap_or(1);
                if !acc.items.contains_key(&item) {
                    acc.item_order.push(item.clone());
                }
                let e = acc.items.entry(item).or_insert((0, HashSet::new()));
                e.0 += qty;
                e.1.insert(corpse.clone());
            }
        }
    }

    if map.is_empty() {
        return Err("No loot rows found in CSV.".to_string());
    }

    let mut enemies = Vec::with_capacity(order.len());
    for key in order {
        let (enemy_name, zone) = key.clone();
        let Acc {
            kills,
            items,
            item_order,
        } = map.remove(&key).unwrap();
        let total_kills = kills.len() as i64;
        let loot = item_order
            .into_iter()
            .map(|item_name| {
                let (qty, corpses) = &items[&item_name];
                ExportedLoot {
                    item_name: item_name.clone(),
                    total_quantity: *qty,
                    times_dropped: corpses.len() as i64,
                }
            })
            .collect();
        enemies.push(ExportedEnemy {
            enemy_name,
            zone,
            total_kills,
            loot,
        });
    }
    Ok(enemies)
}

/// Parse the aggregated CSV drop-rate format. Required column: an enemy name.
/// Optional: total_kills, item_name, total_quantity, times_dropped (any order;
/// common header aliases accepted). Duplicate (enemy, item) rows are summed; an
/// enemy's total_kills is taken as the max seen across its rows (the export
/// repeats it).
fn parse_csv_aggregated(content: &str) -> Result<Vec<ExportedEnemy>, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(content.as_bytes());

    let headers = rdr
        .headers()
        .map_err(|e| format!("Failed to read CSV header: {e}"))?
        .clone();
    let norm = |s: &str| s.trim().to_lowercase().replace(' ', "_");
    let find = |aliases: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| aliases.contains(&norm(h).as_str()))
    };

    let enemy_idx = find(&["enemy_name", "enemy", "monster", "monster_name"]).ok_or_else(|| {
        "CSV is missing an enemy column (expected a header like 'enemy_name').".to_string()
    })?;
    let kills_idx = find(&["total_kills", "kills"]);
    let item_idx = find(&["item_name", "item"]);
    let qty_idx = find(&["total_quantity", "quantity", "qty"]);
    let drops_idx = find(&["times_dropped", "drops", "times"]);
    let zone_idx = find(&[
        "zone",
        "area",
        "area_key",
        "zone_id",
        "zone_name",
        "zone_key",
    ]);

    let parse_int = |s: &str| -> Option<i64> {
        let t = s.trim().replace(',', "");
        if t.is_empty() {
            return None;
        }
        t.parse::<i64>()
            .ok()
            .or_else(|| t.parse::<f64>().ok().map(|f| f as i64))
    };

    use std::collections::HashMap;
    // Keyed by (enemy_name, zone) — drop rates are per zone.
    type Key = (String, Option<String>);
    let mut order: Vec<Key> = Vec::new();
    // (enemy, zone) -> (max_kills, item -> (qty, drops), item insertion order)
    type EnemyDropTable = (i64, HashMap<String, (i64, i64)>, Vec<String>);
    let mut map: HashMap<Key, EnemyDropTable> = HashMap::new();

    for (i, result) in rdr.records().enumerate() {
        let rec = result.map_err(|e| format!("CSV parse error on row {}: {e}", i + 2))?;
        let enemy = rec.get(enemy_idx).unwrap_or("").trim().to_string();
        if enemy.is_empty() {
            continue;
        }
        let zone = zone_idx
            .and_then(|z| rec.get(z))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let key = (enemy, zone);
        if !map.contains_key(&key) {
            order.push(key.clone());
            map.insert(key.clone(), (0, HashMap::new(), Vec::new()));
        }
        let entry = map.get_mut(&key).unwrap();
        if let Some(k) = kills_idx.and_then(|ix| rec.get(ix)).and_then(parse_int)
            && k > entry.0
        {
            entry.0 = k;
        }
        if let Some(ix) = item_idx {
            let item = rec.get(ix).unwrap_or("").trim().to_string();
            if !item.is_empty() {
                let qty = qty_idx
                    .and_then(|q| rec.get(q))
                    .and_then(parse_int)
                    .unwrap_or(0);
                let drops = drops_idx
                    .and_then(|d| rec.get(d))
                    .and_then(parse_int)
                    .unwrap_or(0);
                if !entry.1.contains_key(&item) {
                    entry.2.push(item.clone());
                }
                let li = entry.1.entry(item).or_insert((0, 0));
                li.0 += qty;
                li.1 += drops;
            }
        }
    }

    if map.is_empty() {
        return Err("No data rows found in CSV.".to_string());
    }

    let mut enemies = Vec::with_capacity(order.len());
    for key in order {
        let (enemy_name, zone) = key.clone();
        let (total_kills, items, item_order) = map.remove(&key).unwrap();
        let loot = item_order
            .into_iter()
            .map(|item_name| {
                let (total_quantity, times_dropped) = items[&item_name];
                ExportedLoot {
                    item_name,
                    total_quantity,
                    times_dropped,
                }
            })
            .collect();
        enemies.push(ExportedEnemy {
            enemy_name,
            zone,
            total_kills,
            loot,
        });
    }
    Ok(enemies)
}

/// Detect a SQLite database by its 16-byte file header magic. Import uses this
/// rather than the extension because an imported file's name can't be trusted
/// (and reading a binary SQLite file as UTF-8 text would fail or produce garbage).
fn file_is_sqlite(path: &str) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 16];
    f.read_exact(&mut magic).is_ok() && &magic == b"SQLite format 3\0"
}

/// Read a glogger SQLite drop-rate export (written by `write_sqlite_export`) into
/// the shared `ExportedEnemy` list the importer merges. Opened read-only. Loot is
/// attached to its (enemy, zone) and ordered most-dropped-first. Errors clearly if
/// the file is some other SQLite database (no `enemies` table).
fn parse_sqlite_drop_data(path: &str) -> Result<Vec<ExportedEnemy>, String> {
    let conn =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("Failed to open SQLite file: {e}"))?;

    let table_exists = |name: &str| -> bool {
        conn.query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |_| Ok(true),
        )
        .unwrap_or(false)
    };
    if !table_exists("enemies") {
        return Err(
            "This SQLite file isn't a glogger drop-rate export (no 'enemies' table).".to_string(),
        );
    }

    // Loot grouped by (enemy, zone). A malformed export with no `loot` table just
    // yields lootless enemies rather than erroring.
    use std::collections::HashMap;
    type Key = (String, Option<String>);
    let mut loot_map: HashMap<Key, Vec<ExportedLoot>> = HashMap::new();
    if table_exists("loot") {
        let mut stmt = conn
            .prepare(
                "SELECT enemy_name, zone, item_name, total_quantity, times_dropped
                 FROM loot ORDER BY enemy_name, zone, times_dropped DESC, total_quantity DESC",
            )
            .map_err(|e| format!("Failed to read loot table: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    ExportedLoot {
                        item_name: row.get::<_, String>(2)?,
                        total_quantity: row.get::<_, i64>(3)?,
                        times_dropped: row.get::<_, i64>(4)?,
                    },
                ))
            })
            .map_err(|e| format!("Loot query failed: {e}"))?;
        for r in rows {
            let (enemy_name, zone, loot) = r.map_err(|e| format!("Loot row error: {e}"))?;
            loot_map.entry((enemy_name, zone)).or_default().push(loot);
        }
    }

    let mut stmt = conn
        .prepare("SELECT enemy_name, zone, total_kills FROM enemies ORDER BY enemy_name, zone")
        .map_err(|e| format!("Failed to read enemies table: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| format!("Enemies query failed: {e}"))?;

    let mut enemies = Vec::new();
    for r in rows {
        let (enemy_name, zone, total_kills) = r.map_err(|e| format!("Enemy row error: {e}"))?;
        let loot = loot_map
            .remove(&(enemy_name.clone(), zone.clone()))
            .unwrap_or_default();
        enemies.push(ExportedEnemy {
            enemy_name,
            zone,
            total_kills,
            loot,
        });
    }
    Ok(enemies)
}

/// Import a previously-exported drop-rate file. Accepts a glogger SQLite export
/// (detected by file header), the CSV export, a friend's raw loot-event CSV, or a
/// legacy JSON bundle. The data merges permanently into the local database —
/// removing the source from the "Imported Sources" list (see
/// `delete_imported_source`) no longer deletes it. Tagged by the file's name
/// (`source_label`) so re-importing the same file replaces just that source's rows
/// instead of double-counting. Never touches the player's own
/// `enemy_kills`/ledger ground truth.
#[tauri::command]
pub fn import_kill_loot_database(
    db: State<'_, DbPool>,
    path: String,
) -> Result<ImportSummary, String> {
    let enemies = if file_is_sqlite(&path) {
        parse_sqlite_drop_data(&path)?
    } else {
        let content = fs::read_to_string(&path).map_err(|e| format!("Failed to read file: {e}"))?;
        parse_drop_data(&content)?
    };

    let source_label = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "imported".to_string());

    let conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let tx = conn
        .transaction()
        .map_err(|e| format!("Failed to start transaction: {e}"))?;

    // Idempotent re-import: clear any prior rows for this exact source label.
    tx.execute(
        "DELETE FROM imported_enemy_kill_loot_agg WHERE source_label = ?1",
        [&source_label],
    )
    .map_err(|e| format!("Failed to clear prior loot rows: {e}"))?;
    tx.execute(
        "DELETE FROM imported_enemy_kills_agg WHERE source_label = ?1",
        [&source_label],
    )
    .map_err(|e| format!("Failed to clear prior kill rows: {e}"))?;
    tx.execute(
        "INSERT INTO imported_kill_sources (source_label, display_name, imported_at)
         VALUES (?1, ?2, CURRENT_TIMESTAMP)
         ON CONFLICT(source_label) DO UPDATE SET imported_at = CURRENT_TIMESTAMP",
        rusqlite::params![source_label, source_label],
    )
    .map_err(|e| format!("Failed to record import source: {e}"))?;

    let mut loot_rows_imported = 0usize;
    for enemy in &enemies {
        tx.execute(
            "INSERT INTO imported_enemy_kills_agg (source_label, enemy_name, total_kills, zone) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![source_label, enemy.enemy_name, enemy.total_kills, enemy.zone],
        )
        .map_err(|e| format!("Failed to import enemy '{}': {e}", enemy.enemy_name))?;

        for loot in &enemy.loot {
            tx.execute(
                "INSERT INTO imported_enemy_kill_loot_agg
                    (source_label, enemy_name, item_name, total_quantity, times_dropped, zone)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    source_label,
                    enemy.enemy_name,
                    loot.item_name,
                    loot.total_quantity,
                    loot.times_dropped,
                    enemy.zone
                ],
            )
            .map_err(|e| format!("Failed to import loot row: {e}"))?;
            loot_rows_imported += 1;
        }
    }

    tx.commit()
        .map_err(|e| format!("Failed to commit import: {e}"))?;

    Ok(ImportSummary {
        source_label,
        enemies_imported: enemies.len(),
        loot_rows_imported,
    })
}

#[derive(Serialize, specta::Type)]
pub struct ImportedSource {
    pub source_label: String,
    pub display_name: String,
    pub imported_at: String,
    #[specta(type = u32)]
    pub enemy_count: i64,
}

#[tauri::command]
pub fn list_imported_sources(db: State<'_, DbPool>) -> Result<Vec<ImportedSource>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT s.source_label, s.display_name, datetime(s.imported_at),
                    (SELECT COUNT(*) FROM imported_enemy_kills_agg a WHERE a.source_label = s.source_label)
             FROM imported_kill_sources s
             ORDER BY s.imported_at DESC",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([], |row| {
            Ok(ImportedSource {
                source_label: row.get(0)?,
                display_name: row.get(1)?,
                imported_at: row.get(2)?,
                enemy_count: row.get(3)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    let mut sources = Vec::new();
    for row in rows {
        sources.push(row.map_err(|e| format!("Row error: {e}"))?);
    }
    Ok(sources)
}

/// Remove an entry from the "Imported Sources" list. This only drops the
/// bookkeeping row; the imported kill/loot data stays merged in the database
/// permanently (migration v53 removed the `ON DELETE CASCADE` that used to wipe
/// it). The aggregate rows keep their `source_label`, so re-importing the same
/// file later still cleanly replaces them rather than double-counting.
#[tauri::command]
pub fn delete_imported_source(db: State<'_, DbPool>, source_label: String) -> Result<(), String> {
    let conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    conn.execute(
        "DELETE FROM imported_kill_sources WHERE source_label = ?1",
        [&source_label],
    )
    .map_err(|e| format!("Failed to delete import source: {e}"))?;
    Ok(())
}

#[derive(Serialize, specta::Type)]
pub struct ExtractDetail {
    pub corpse_name: Option<String>,
    pub skill: String,
    #[specta(type = u32)]
    pub times: i64,
    #[specta(type = u32)]
    pub total_quantity: i64,
    /// Representative (current) values. Skill/anatomy levels only ever rise, so
    /// MAX is the player's latest level; equipment bonus is stable per setup.
    #[specta(type = Option<u32>)]
    pub skill_level: Option<i64>,
    #[specta(type = Option<u32>)]
    pub equipment_bonus: Option<i64>,
    pub anatomy_family: Option<String>,
    #[specta(type = Option<u32>)]
    pub anatomy_level: Option<i64>,
}

/// Per-corpse butchering/skinning detail for an item: the conditions under which
/// it was harvested (Butchering/Skinning level, equipment bonus, and the anatomy
/// family + level for that monster type). Drives the farming item hover tooltip.
#[tauri::command]
pub fn get_corpse_extract_details(
    db: State<'_, DbPool>,
    item_name: String,
) -> Result<Vec<ExtractDetail>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT corpse_name, skill, COUNT(*) AS times, SUM(quantity) AS total_quantity,
                    MAX(skill_level), MAX(equipment_bonus), anatomy_family, MAX(anatomy_level)
             FROM corpse_extracts
             WHERE item_name = ?1
             GROUP BY corpse_name, skill, anatomy_family
             ORDER BY total_quantity DESC",
        )
        .map_err(|e| format!("Failed to prepare extract query: {e}"))?;
    let rows = stmt
        .query_map([&item_name], |row| {
            Ok(ExtractDetail {
                corpse_name: row.get(0)?,
                skill: row.get(1)?,
                times: row.get(2)?,
                total_quantity: row.get(3)?,
                skill_level: row.get(4)?,
                equipment_bonus: row.get(5)?,
                anatomy_family: row.get(6)?,
                anatomy_level: row.get(7)?,
            })
        })
        .map_err(|e| format!("Failed to query extract details: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read extract details: {e}"))?;
    Ok(rows)
}

#[derive(Serialize, specta::Type)]
pub struct EnemyHarvestStat {
    pub item_name: String,
    /// "Butchering" or "Skinning".
    pub skill: String,
    #[specta(type = u32)]
    pub total_quantity: i64,
    /// How many harvest pulls yielded this item.
    #[specta(type = u32)]
    pub times: i64,
}

#[derive(Serialize, specta::Type)]
pub struct EnemyHarvestStats {
    pub corpse_name: String,
    /// Total harvest yields recorded for this corpse type.
    #[specta(type = u32)]
    pub total_extracts: i64,
    pub harvests: Vec<EnemyHarvestStat>,
}

/// Harvest (skinning/butchering) breakdown for a given corpse/monster name — what
/// it extracts into and how often. The `corpse_extracts.corpse_name` is the same
/// "Search Corpse of X" name stored as `enemy_kills.enemy_name`, so callers pass
/// the monster's display name. Local-only — extracts have no imported counterpart.
#[tauri::command]
pub fn get_enemy_harvest_stats(
    db: State<'_, DbPool>,
    corpse_name: String,
) -> Result<EnemyHarvestStats, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT item_name, skill, SUM(quantity), COUNT(*)
             FROM corpse_extracts
             WHERE corpse_name = ?1
             GROUP BY item_name, skill
             ORDER BY SUM(quantity) DESC",
        )
        .map_err(|e| format!("Failed to prepare harvest query: {e}"))?;
    let rows = stmt
        .query_map([&corpse_name], |row| {
            Ok(EnemyHarvestStat {
                item_name: row.get::<_, String>(0)?,
                skill: row.get::<_, String>(1)?,
                total_quantity: row.get::<_, i64>(2)?,
                times: row.get::<_, i64>(3)?,
            })
        })
        .map_err(|e| format!("Harvest query failed: {e}"))?;
    let mut harvests = Vec::new();
    let mut total_extracts = 0i64;
    for row in rows {
        let row = row.map_err(|e| format!("Harvest row error: {e}"))?;
        total_extracts += row.times;
        harvests.push(row);
    }
    Ok(EnemyHarvestStats {
        corpse_name,
        total_extracts,
        harvests,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use rusqlite::Connection;

    static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Panic-safe temp-dir guard: `Drop` removes the directory (best-effort)
    /// even when an assertion unwinds.
    struct TempDirGuard {
        path: std::path::PathBuf,
    }

    impl std::ops::Deref for TempDirGuard {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn temp_dir(prefix: &str) -> TempDirGuard {
        // Fresh per invocation (nanos + counter + create_dir retry) so a stale
        // PID-recycled directory can never feed fixtures to a later run.
        loop {
            let n = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("{prefix}_{}_{nanos}_{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break TempDirGuard { path: dir },
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("tmp dir {}: {e}", dir.display()),
            }
        }
    }

    /// Panic-safe temp DB path: reserves a fresh file with `create_new` so a
    /// stale PID-recycled path is never reused, and `Drop` removes the DB plus
    /// its SQLite sidecars.
    struct TempDbGuard {
        path: std::path::PathBuf,
    }

    impl TempDbGuard {
        fn new(prefix: &str) -> Self {
            loop {
                let n = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos();
                let path = std::env::temp_dir()
                    .join(format!("{prefix}_{}_{nanos}_{n}.db", std::process::id()));
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                {
                    Ok(_) => break TempDbGuard { path },
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("temp db {}: {e}", path.display()),
                }
            }
        }

        fn path(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for TempDbGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            for suffix in ["-wal", "-shm", "-journal"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
            }
        }
    }

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        // Mirror production: cascades are only meaningful with FKs enforced.
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        run_migrations(&conn, None).unwrap();
        conn
    }

    fn record_test_kill(
        conn: &Connection,
        character: &str,
        server: &str,
        entity: &str,
        ts: &str,
    ) -> Option<i64> {
        record_enemy_kill(
            conn,
            character,
            server,
            "City Slime",
            entity,
            "Claw 9",
            1822,
            7,
            Some("Serbule"),
            ts,
        )
        .unwrap()
    }

    #[test]
    fn kill_identity_distinguishes_character_server_entity_and_timestamp() {
        let conn = setup();
        let ts = "2026-11-17 12:00:00";
        let first = record_test_kill(&conn, "T", "Dreva", "42", ts).unwrap();
        assert_eq!(record_test_kill(&conn, "T", "Dreva", "42", ts), None);
        for (character, server, entity, timestamp) in [
            ("Other", "Dreva", "42", ts),
            ("T", "Other", "42", ts),
            ("T", "Dreva", "43", ts),
            ("T", "Dreva", "42", "2026-11-17 12:00:01"),
        ] {
            assert_ne!(
                record_test_kill(&conn, character, server, entity, timestamp).unwrap(),
                first
            );
        }
        let row: (String, String, i64, i64, Option<String>, Option<String>) = conn.query_row(
            "SELECT enemy_name, killing_ability, health_damage, armor_damage, zone, combat_skills FROM enemy_kills WHERE id = ?1",
            [first],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        ).unwrap();
        assert_eq!(
            row,
            (
                "City Slime".into(),
                "Claw 9".into(),
                1822,
                7,
                Some("Serbule".into()),
                None
            )
        );
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM enemy_kills", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 5);
    }

    #[test]
    fn boss_kill_times_scopes_by_identity_and_prefilters_boss_like() {
        let conn = setup();
        let kill = |name: &str, character: &str, server: &str, entity: &str, ts: &str, dmg: i64| {
            record_enemy_kill(
                &conn, character, server, name, entity, "Claw 9", dmg, 0, None, ts,
            )
            .unwrap()
        };
        kill("Boss Vex", "T", "Dreva", "e1", "2026-11-17 12:00:00", 9000);
        kill("Boss Vex", "T", "Dreva", "e2", "2026-11-17 12:30:00", 9000);
        // Ordinary mob: high enough to be a real kill, nowhere near boss-like.
        kill("City Slime", "T", "Dreva", "e3", "2026-11-17 12:31:00", 500);
        // Prefix arm fires even at low damage.
        kill(
            "Elite Guard",
            "T",
            "Dreva",
            "e4",
            "2026-11-17 12:32:00",
            100,
        );
        // Another character's boss must not leak into the scoped view.
        kill(
            "Boss Vex",
            "Other",
            "Dreva",
            "e5",
            "2026-11-17 12:33:00",
            9000,
        );
        // Legacy row with NULL identity stays visible to every character.
        conn.execute(
            "INSERT INTO enemy_kills (enemy_name, enemy_entity_id, killing_ability, health_damage, armor_damage,
                 killed_at, character_name, server_name)
             VALUES ('Named Rat', 'e6', 'Claw 9', 50, 0, '2026-11-17 12:34:00', NULL, NULL)",
            [],
        ).unwrap();

        let scoped: Vec<(String, String)> = boss_kill_times(&conn, Some("T"), Some("Dreva"))
            .unwrap()
            .into_iter()
            .map(|r| (r.enemy_name, r.killed_at))
            .collect();
        assert_eq!(
            scoped,
            vec![
                ("Boss Vex".into(), "2026-11-17 12:00:00".into()),
                ("Boss Vex".into(), "2026-11-17 12:30:00".into()),
                ("Elite Guard".into(), "2026-11-17 12:32:00".into()),
                ("Named Rat".into(), "2026-11-17 12:34:00".into()),
            ]
        );

        let global = boss_kill_times(&conn, None, None).unwrap();
        assert_eq!(global.len(), 5);
        assert!(
            global
                .iter()
                .any(|r| r.enemy_name == "Boss Vex" && r.killed_at == "2026-11-17 12:33:00")
        );
    }

    /// Mine-scope loot through the read-time join, sorted for determinism
    /// (`mine_loot_rows` groups without ORDER BY).
    fn loot_rows(conn: &Connection) -> Vec<(String, i64, i64)> {
        let mut rows =
            mine_loot_rows(conn, "City Slime", &ZoneFilter::All, &LoadoutFilter::All).unwrap();
        rows.sort();
        rows
    }

    /// Per-kill attribution through the shared join (kill id → summed qty),
    /// proving which kill a receipt resolved to — not just the item totals.
    fn attributed_qty(conn: &Connection) -> Vec<(i64, i64)> {
        let join_on = kill_receipt_join_on("k", "it");
        conn.prepare(&format!(
            "SELECT k.id, SUM(it.quantity) FROM enemy_kills k
             JOIN item_transactions it ON {join_on}
             GROUP BY k.id ORDER BY k.id"
        ))
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    #[test]
    fn loot_link_window_includes_endpoints_but_excludes_future_and_expired_kills() {
        let conn = setup();
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        for (character, server, entity, ts, item) in [
            ("T", "Dreva", "42", "2026-11-17 12:00:00", "Immediate"),
            ("T", "Dreva", "42", "2026-11-17 12:30:00", "At limit"),
            ("T", "Dreva", "42", "2026-11-17 11:59:59", "Before"),
            ("T", "Dreva", "42", "2026-11-17 12:30:01", "Expired"),
            (
                "Other",
                "Dreva",
                "42",
                "2026-11-17 12:01:00",
                "Other character",
            ),
            ("T", "Other", "42", "2026-11-17 12:01:00", "Other server"),
            ("T", "Dreva", "43", "2026-11-17 12:01:00", "Other entity"),
        ] {
            insert_test_receipt(&conn, character, server, entity, ts, item);
        }
        // Inclusive both ends, identity-scoped: only the two in-window rows.
        assert_eq!(
            loot_rows(&conn),
            vec![
                ("At limit".to_string(), 2, 1),
                ("Immediate".to_string(), 2, 1)
            ]
        );
        // Re-query is idempotent: no heal runs, nothing accumulates.
        assert_eq!(loot_rows(&conn), loot_rows(&conn));
    }

    #[test]
    fn loot_uses_latest_matching_kill_and_replays_are_silent() {
        let conn = setup();
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        let latest = record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:10:00").unwrap();
        // More recent rows belonging to another identity/entity must not win.
        for (character, server, entity) in [
            ("Other", "Dreva", "42"),
            ("T", "Other", "42"),
            ("T", "Dreva", "43"),
        ] {
            record_test_kill(&conn, character, server, entity, "2026-11-17 12:11:00").unwrap();
        }
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:12:00", "Salad");
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 2, 1)]);
        // Re-query idempotent: the SELECT computes the same match every time.
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 2, 1)]);
        // Attributed to the newest matching kill, not the older one.
        assert_eq!(
            attributed_qty(&conn)
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            vec![latest]
        );
    }

    /// D5-56, join resolution: two same-item receipts from one kill are two
    /// SUM contributions (the retired `(kill_id, item, qty, receipt_ts)` link
    /// key still collapsed identical same-second stacks to one loot row;
    /// the join counts ledger rows directly where both stacks survive).
    #[test]
    fn same_item_receipts_sum_both_contributions() {
        let conn = setup();
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:01:00", "Salad");
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:02:00", "Salad");
        assert_eq!(
            loot_rows(&conn),
            vec![("Salad".to_string(), 4, 1)],
            "two receipts: two SUM contributions, one kill in times_dropped"
        );
    }

    /// Residual fix (replaces the same-second-design section-5 residual):
    /// the ledger holds one row per genuine same-second receipt (distinct
    /// `source_line_id`s), and the read-time join counts both ledger rows
    /// directly — identical same-qty stacks now both land in SUM.
    #[test]
    fn same_second_twins_keep_two_ledger_rows_and_link_by_qty() {
        let ledger_row = |conn: &Connection, qty: i64, line: &str| {
            conn.execute(
                "INSERT INTO item_transactions (timestamp, character_name, server_name, item_name, quantity, context, source, from_entity_id, source_line_id)
                 VALUES ('2026-11-17 12:01:00', 'T', 'Dreva', 'Salad', ?1, 'inventory', 'chat_status', 42, ?2)",
                rusqlite::params![qty, line],
            )
            .unwrap();
        };
        // Distinct-qty stacks: two genuine receipts, both counted.
        let conn = setup();
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        ledger_row(&conn, 2, "Chat.log:11");
        ledger_row(&conn, 3, "Chat.log:12");
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 5, 1)]);
        let ledger: i64 = conn
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ledger, 2, "two genuine receipts keep two ledger rows");
        // Identical-qty residual fixed: two ledger rows, both summed.
        let conn = setup();
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        ledger_row(&conn, 2, "Chat.log:11");
        ledger_row(&conn, 2, "Chat.log:12");
        assert_eq!(
            loot_rows(&conn),
            vec![("Salad".to_string(), 4, 1)],
            "identical same-qty stacks both count in SUM now (residual fix)"
        );
    }

    fn insert_test_receipt(
        conn: &Connection,
        character: &str,
        server: &str,
        entity: &str,
        ts: &str,
        item: &str,
    ) {
        conn.execute(
            "INSERT INTO item_transactions (timestamp, character_name, server_name, item_name, quantity, context, source, from_entity_id)
             VALUES (?1, ?2, ?3, ?4, 2, 'inventory', 'chat_status', ?5)",
            rusqlite::params![ts, character, server, item, entity],
        ).unwrap();
    }

    #[test]
    fn late_receipt_visible_without_heal_and_replays_stay_silent() {
        let conn = setup();
        let ts = "2026-11-17 12:00:00";
        record_test_kill(&conn, "T", "Dreva", "42", ts).unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:01:00", "Salad");
        // No heal call exists: the late receipt is visible on the next query.
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 2, 1)]);
        // Kill rescan replays stay silent and change nothing.
        assert_eq!(record_test_kill(&conn, "T", "Dreva", "42", ts), None);
        assert_eq!(record_test_kill(&conn, "T", "Dreva", "42", ts), None);
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 2, 1)]);
        assert_eq!(
            mine_total_kills(&conn, "City Slime", &ZoneFilter::All, &LoadoutFilter::All).unwrap(),
            1
        );
    }

    /// D5-55, join resolution: a receipt in K1+K2 windows attributes to K2
    /// only, from both read directions, with no heal. Replaying either kill
    /// (the `record_enemy_kill` None path) changes nothing.
    #[test]
    fn receipt_attributes_to_newest_kill_only() {
        let conn = setup();
        let older = record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        let newer = record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:10:00").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:12:00", "Salad");
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 2, 1)]);
        assert_eq!(
            attributed_qty(&conn),
            vec![(newer, 2)],
            "receipt in both windows belongs to the newer kill, never the older"
        );
        // Full rescan replay of both kills changes nothing.
        assert_eq!(
            record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00"),
            None
        );
        assert_eq!(
            record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:10:00"),
            None
        );
        assert_eq!(attributed_qty(&conn), vec![(newer, 2)]);
        assert!(older != newer, "sanity: two distinct kill rows");
    }

    /// Newest-wins anti-join pin: three same-entity kills sharing one window;
    /// each receipt attributes to exactly the newest kill covering it. R1
    /// predates K2 (K1 only), R2 sits in K1+K2 windows (K2), R3 sits in all
    /// three windows (K3).
    #[test]
    fn newest_wins_anti_join_over_three_kills_in_one_window() {
        let conn = setup();
        let k1 = record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        let k2 = record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:10:00").unwrap();
        let k3 = record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:20:00").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:05:00", "Apple");
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:12:00", "Salad");
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:25:00", "Bone");
        assert_eq!(attributed_qty(&conn), vec![(k1, 2), (k2, 2), (k3, 2)]);
        assert_eq!(
            loot_rows(&conn),
            vec![
                ("Apple".to_string(), 2, 1),
                ("Bone".to_string(), 2, 1),
                ("Salad".to_string(), 2, 1),
            ]
        );
    }

    /// Index pins on production query shapes: every mine-scope read must hit
    /// `idx_item_tx_kill_join`, never fall back to a full ledger scan per
    /// kill (the v94 full-core spin the covering index was built to kill).
    /// Filler rows force the planner past the tiny-table scan preference.
    /// Shapes pinned (mirroring the reader SQL verbatim):
    /// mine_loot_rows GROUP BY, the DISTINCT search arm (CROSS JOIN,
    /// kill-driven), and the veto double-NOT-EXISTS.
    #[test]
    fn join_shapes_hit_covering_index_not_ledger_scan() {
        let conn = setup();
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-11-17 12:01:00", "Salad");
        for i in 0..300 {
            insert_test_receipt(
                &conn,
                "T",
                "Dreva",
                "99",
                &format!("2026-11-{:02} 12:01:00", (i % 27) + 1),
                "Filler",
            );
        }
        // Filler rows carry an unattributed entity: the INNER JOIN excludes
        // them, so only the kill's own receipt surfaces.
        assert_eq!(loot_rows(&conn), vec![("Salad".to_string(), 2, 1)]);
        let join_on = kill_receipt_join_on("k", "it");
        let check = |label: &str, sql: String| {
            let plan: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert!(!plan.is_empty(), "{label}: query plan must not be empty");
            assert!(
                plan.iter().any(|d| d.contains("idx_item_tx_kill_join")),
                "{label}: join must use the covering index, plan was: {plan:?}"
            );
            assert!(
                !plan.iter().any(|d| d.contains("SCAN it")),
                "{label}: join must not full-scan the ledger per kill, plan was: {plan:?}"
            );
        };
        // mine_loot_rows GROUP BY (enemy-filtered).
        check(
            "mine_loot_rows",
            format!(
                "SELECT it.item_name, SUM(it.quantity), COUNT(DISTINCT k.id)
                 FROM enemy_kills k JOIN item_transactions it ON {join_on}
                 WHERE k.enemy_name = 'City Slime' GROUP BY it.item_name"
            ),
        );
        // DISTINCT search arm (unfiltered, CROSS JOIN kill-driven).
        check(
            "search_distinct",
            format!(
                "SELECT DISTINCT k.enemy_name, k.zone, it.item_name
                 FROM enemy_kills k CROSS JOIN item_transactions it ON {join_on}"
            ),
        );
        // Veto double-NOT-EXISTS (death lookup + join lookup per kill).
        // Mirrors the production veto verbatim via the shared helpers.
        let veto_on = death_veto_window_on("k", "d");
        check(
            "veto",
            format!(
                "SELECT COUNT(*) FROM enemy_kills k WHERE k.enemy_name = 'City Slime'
                 AND NOT EXISTS (
                    SELECT 1 FROM character_deaths d
                     WHERE d.character_name = k.character_name AND d.server_name = k.server_name
                       AND {veto_on}
                       AND NOT EXISTS (SELECT 1 FROM item_transactions it WHERE {join_on})
                 )"
            ),
        );
    }

    /// Join purity: the attributed history is a pure function of the kill +
    /// receipt sets — the chronological scan order and the newest-first scan
    /// order converge on the same match with no heal in either path. A
    /// receipt in both windows belongs to the newer kill; one predating the
    /// newer kill stays with the older.
    #[test]
    fn join_history_is_pure_function_of_kill_and_receipt_sets() {
        fn history(conn: &Connection) -> Vec<(String, String, i64)> {
            let join_on = kill_receipt_join_on("k", "it");
            conn.prepare(&format!(
                "SELECT k.killed_at, it.item_name, SUM(it.quantity) FROM enemy_kills k
                 JOIN item_transactions it ON {join_on}
                 GROUP BY k.killed_at, it.item_name ORDER BY k.killed_at, it.item_name"
            ))
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        }
        let expected = vec![
            ("2026-11-17 12:00:00".to_string(), "Apple".to_string(), 2),
            ("2026-11-17 12:10:00".to_string(), "Salad".to_string(), 2),
        ];
        // Order A: chronological scan — kill lines then their receipts, then
        // a full rescan replay over everything.
        let a = setup();
        record_test_kill(&a, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        insert_test_receipt(&a, "T", "Dreva", "42", "2026-11-17 12:05:00", "Apple");
        record_test_kill(&a, "T", "Dreva", "42", "2026-11-17 12:10:00").unwrap();
        insert_test_receipt(&a, "T", "Dreva", "42", "2026-11-17 12:12:00", "Salad");
        assert_eq!(
            record_test_kill(&a, "T", "Dreva", "42", "2026-11-17 12:00:00"),
            None
        );
        assert_eq!(
            record_test_kill(&a, "T", "Dreva", "42", "2026-11-17 12:10:00"),
            None
        );
        // Order B: newest-first scan — receipts land before their kill lines,
        // then the same rescan replay. No backlink exists to attach them;
        // the join matches them anyway.
        let b = setup();
        insert_test_receipt(&b, "T", "Dreva", "42", "2026-11-17 12:12:00", "Salad");
        record_test_kill(&b, "T", "Dreva", "42", "2026-11-17 12:10:00").unwrap();
        insert_test_receipt(&b, "T", "Dreva", "42", "2026-11-17 12:05:00", "Apple");
        record_test_kill(&b, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        assert_eq!(
            record_test_kill(&b, "T", "Dreva", "42", "2026-11-17 12:00:00"),
            None
        );
        assert_eq!(
            record_test_kill(&b, "T", "Dreva", "42", "2026-11-17 12:10:00"),
            None
        );
        assert_eq!(history(&a), expected);
        assert_eq!(
            history(&b),
            expected,
            "scan order must not change the history"
        );
    }

    #[test]
    fn death_veto_is_forward_only_inclusive_and_identity_scoped() {
        for (character, server, died_at, expected) in [
            ("T", "Dreva", "2026-11-17 11:59:59", 1),
            ("T", "Dreva", "2026-11-17 12:00:00", 0),
            ("T", "Dreva", "2026-11-17 12:05:00", 0),
            ("T", "Dreva", "2026-11-17 12:05:01", 1),
            ("Other", "Dreva", "2026-11-17 12:00:01", 1),
            ("T", "Other", "2026-11-17 12:00:01", 1),
        ] {
            let conn = setup();
            record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
            conn.execute(
                "INSERT INTO character_deaths (character_name, server_name, died_at, killer_name, killing_ability, health_damage)
                 VALUES (?1, ?2, ?3, 'Rat', 'Bite', 1)",
                rusqlite::params![character, server, died_at],
            ).unwrap();
            assert_eq!(
                mine_total_kills(&conn, "City Slime", &ZoneFilter::All, &LoadoutFilter::All)
                    .unwrap(),
                expected,
                "death for {character}/{server} at {died_at}"
            );
        }
    }

    /// Died-before-looting veto (live 2026-11-17): City Slime #488970 killed
    /// 17:08:21, player died 17:08:22, no receipt — the lootless kill must not
    /// dilute the denominator, while a looted kill near a death still counts.
    #[test]
    fn mine_total_kills_vetoes_lootless_kill_before_death() {
        let conn = setup();
        conn.execute_batch(
            "INSERT INTO enemy_kills (enemy_name, enemy_entity_id, killing_ability, killed_at, character_name, server_name) VALUES
                ('City Slime', '488976', 'Smell Fear 8', '2026-11-17 17:06:36', 'T', 'Dreva'),
                ('City Slime', '488970', 'Pack Attack 7', '2026-11-17 17:08:21', 'T', 'Dreva');
             INSERT INTO item_transactions (timestamp, character_name, server_name, item_name, quantity, context, source, from_entity_id) VALUES
                ('2026-11-17 17:06:39', 'T', 'Dreva', 'Support Local Fauna Initiative', 1, 'loot', 'chat_status', 488976);
             INSERT INTO character_deaths (character_name, server_name, died_at, killer_name, killing_ability, health_damage) VALUES
                ('T', 'Dreva', '2026-11-17 17:08:22', 'Ratkin Mugger', 'Pound', 35);",
        )
        .unwrap();
        let total =
            mine_total_kills(&conn, "City Slime", &ZoneFilter::All, &LoadoutFilter::All).unwrap();
        // Looted kill counts; the lootless kill 1s before death is vetoed.
        assert_eq!(total, 1);
    }

    /// Death-veto family-awareness (residual from #363): the old space-format
    /// window was a benign no-op on mixed families — a time-only kill never
    /// matched a full-date death, so the lootless kill inflated the
    /// denominator. The arms are independent per-family disjuncts (mirroring
    /// the #363 evening fix): full rows compare exact stamps with T-family
    /// deaths normalized, time-only kills compare time-of-day whatever family
    /// the death arrived in. Each case is an isolated DB (one kill + one
    /// death, no receipt unless noted), so the total is 0 when vetoed, 1
    /// when counted. The veto only ever removes denominator rows — never a
    /// wrong attribution.
    #[test]
    fn death_veto_is_family_aware_across_mixed_timestamp_families() {
        let lootless_kill = |conn: &Connection, entity: &str, killed_at: &str| {
            record_test_kill(conn, "T", "Dreva", entity, killed_at).unwrap();
        };
        let die = |conn: &Connection, died_at: &str| {
            conn.execute(
                "INSERT INTO character_deaths (character_name, server_name, died_at, killer_name, killing_ability, health_damage)
                 VALUES ('T', 'Dreva', ?1, 'Rat', 'Bite', 1)",
                rusqlite::params![died_at],
            )
            .unwrap();
        };
        let total = |conn: &Connection| {
            mine_total_kills(conn, "City Slime", &ZoneFilter::All, &LoadoutFilter::All).unwrap()
        };

        // Time-only kill + full-date death inside the time-of-day window:
        // the veto fires (the old lexicographic window missed this entirely).
        let conn = setup();
        lootless_kill(&conn, "42", "19:29:10");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 0, "mixed-family death in window must veto");

        // Same shapes, death on the inclusive upper edge: still vetoes.
        let conn = setup();
        lootless_kill(&conn, "42", "19:29:10");
        die(&conn, "2026-04-13 19:34:10");
        assert_eq!(total(&conn), 0, "window upper edge is inclusive");

        // Same shapes, death one second past the window: no veto, no
        // over-match from the time arm.
        let conn = setup();
        lootless_kill(&conn, "42", "19:29:10");
        die(&conn, "2026-04-13 19:34:11");
        assert_eq!(total(&conn), 1, "death past the window must not veto");

        // Same shapes, death before the kill: forward-only holds across
        // families too.
        let conn = setup();
        lootless_kill(&conn, "42", "19:29:10");
        die(&conn, "2026-04-13 19:29:09");
        assert_eq!(total(&conn), 1, "death before the kill must not veto");

        // Evening hour (the #363 shape): a `2x:xx:xx` time-only kill sorts
        // after any same-day full stamp at byte 1, so a shared outer bound
        // could never match it — the arms stay independent disjuncts.
        let conn = setup();
        lootless_kill(&conn, "43", "21:45:00");
        die(&conn, "2026-04-13 21:47:00");
        assert_eq!(
            total(&conn),
            0,
            "evening mixed-family death in window must veto"
        );
        let conn = setup();
        lootless_kill(&conn, "43", "21:45:00");
        die(&conn, "2026-04-13 22:16:00");
        assert_eq!(
            total(&conn),
            1,
            "evening death past the window must not veto"
        );

        // T-family death against a space kill: `datetime()` normalizes the T
        // onto the contract, so the in-window death vetoes (the old raw
        // comparison missed it: 'T' > ' ' at byte 10 broke the upper bound).
        let conn = setup();
        lootless_kill(&conn, "44", "2026-11-17 12:00:00");
        die(&conn, "2026-11-17T12:02:00+00:00");
        assert_eq!(total(&conn), 0, "T-family death in window must veto");

        // Dateless death against a dated kill: no ordering without a date,
        // so no veto — the kill counts (accepted, denominator-only).
        let conn = setup();
        lootless_kill(&conn, "44", "2026-11-17 12:00:00");
        die(&conn, "12:00:01");
        assert_eq!(
            total(&conn),
            1,
            "dateless death must never veto a dated kill"
        );

        // Loot proves the corpse was reached: a looted dated kill with an
        // in-window death still counts.
        let conn = setup();
        lootless_kill(&conn, "45", "2026-11-17 12:00:00");
        insert_test_receipt(&conn, "T", "Dreva", "45", "2026-11-17 12:01:00", "Salad");
        die(&conn, "2026-11-17 12:02:00");
        assert_eq!(total(&conn), 1, "looted kill is never vetoed");
    }

    /// Time-only kill loot visible to the death-veto guard (handoff from
    /// #376): the veto's receipt guard keys on the shared join, whose old
    /// lexicographic window never matched a time-only kill to a dated
    /// receipt — a looted legacy kill with an in-window death was wrongly
    /// vetoed. Each case is an isolated DB (one kill + one death + at most
    /// one receipt), so the total is 0 when vetoed, 1 when the guard sees
    /// the loot. The veto only ever removes denominator rows — never a
    /// wrong attribution.
    #[test]
    fn time_only_kill_loot_visible_to_death_veto_guard() {
        let kill = |conn: &Connection, entity: &str, killed_at: &str| {
            record_test_kill(conn, "T", "Dreva", entity, killed_at).unwrap();
        };
        let receive = |conn: &Connection, entity: &str, ts: &str| {
            insert_test_receipt(conn, "T", "Dreva", entity, ts, "Salad");
        };
        let die = |conn: &Connection, died_at: &str| {
            conn.execute(
                "INSERT INTO character_deaths (character_name, server_name, died_at, killer_name, killing_ability, health_damage)
                 VALUES ('T', 'Dreva', ?1, 'Rat', 'Bite', 1)",
                rusqlite::params![died_at],
            )
            .unwrap();
        };
        let total = |conn: &Connection| {
            mine_total_kills(conn, "City Slime", &ZoneFilter::All, &LoadoutFilter::All).unwrap()
        };

        // Lootless baseline: the in-window death vetoes (pins #376, unchanged).
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(
            total(&conn),
            0,
            "lootless time-only kill in window must veto"
        );

        // THE FIX, live order (kill first, English-first): a dated receipt in
        // the time-of-day loot window proves the corpse was reached.
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        receive(&conn, "42", "2026-04-13 19:29:40");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 1, "dated loot must protect a time-only kill");

        // Rescan order (receipt first, JSON-first): the read-time join is a
        // pure function of the sets, so arrival order changes nothing.
        let conn = setup();
        receive(&conn, "42", "2026-04-13 19:29:40");
        kill(&conn, "42", "19:29:10");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 1, "receipt-first order must protect too");

        // T-family receipt (JSON-path stamp): `time()` normalizes it onto the
        // same time-of-day window.
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        receive(&conn, "42", "2026-04-13T19:29:40+00:00");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(
            total(&conn),
            1,
            "T-family loot must protect a time-only kill"
        );

        // Time-only receipt (legacy pair): matched before via the shared
        // lexicographic shape and still matches — preservation pin.
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        receive(&conn, "42", "19:29:40");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 1, "time-only loot still protects");

        // Inclusive loot-window upper edge (+30:00): still the kill's loot.
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        receive(&conn, "42", "2026-04-13 19:59:10");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 1, "loot-window upper edge is inclusive");

        // One second past the loot window: the guard stays blind, so the
        // in-window death vetoes — the time arm must not over-match.
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        receive(&conn, "42", "2026-04-13 19:59:11");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 0, "loot past the window must not protect");

        // Receipt before the kill: forward-only, the kill stays lootless.
        let conn = setup();
        kill(&conn, "42", "19:29:10");
        receive(&conn, "42", "2026-04-13 19:29:09");
        die(&conn, "2026-04-13 19:29:35");
        assert_eq!(total(&conn), 0, "receipt before the kill must not protect");

        // Evening hour (the #363 byte-1 shape): a `2x:xx:xx` kill with dated
        // loot + death in the time-of-day windows.
        let conn = setup();
        kill(&conn, "43", "21:45:00");
        receive(&conn, "43", "2026-04-13 21:47:00");
        die(&conn, "2026-04-13 21:47:30");
        assert_eq!(total(&conn), 1, "evening dated loot must protect");
    }

    /// Time-of-day attribution for time-only kills: a dated receipt in the
    /// kill's 30-minute time-of-day window attributes to it; receipts
    /// outside the window never do; and a dated same-entity kill whose full
    /// window contains the receipt wins (dated-wins anti-join disjunct), so
    /// loot is never double-attributed — not even for evening kills, which
    /// sort after every dated stamp and could never lose the raw
    /// comparison. Midnight wraparound (kill 23:58, receipt 00:05) misses —
    /// accepted, the receipt stays unattributed.
    #[test]
    fn time_only_kill_attributes_dated_receipt_by_time_of_day() {
        let conn = setup();
        let morning = record_test_kill(&conn, "T", "Dreva", "42", "19:29:10").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-04-13 19:29:35", "Apple");
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-04-13 19:59:10", "Edge");
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-04-13 19:59:11", "Expired");
        insert_test_receipt(&conn, "T", "Dreva", "42", "2026-04-13 19:29:09", "Before");
        // Evening: a dated same-entity kill covers Bone, so the time-only
        // kill must not claim it too.
        let evening_dated =
            record_test_kill(&conn, "T", "Dreva", "43", "2026-04-13 21:47:00").unwrap();
        record_test_kill(&conn, "T", "Dreva", "43", "21:45:00").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "43", "2026-04-13 21:48:00", "Bone");
        // Midnight wraparound: accepted miss, stays unattributed.
        record_test_kill(&conn, "T", "Dreva", "44", "23:58:00").unwrap();
        insert_test_receipt(&conn, "T", "Dreva", "44", "2026-04-14 00:05:00", "NightOwl");
        assert_eq!(
            loot_rows(&conn),
            vec![
                ("Apple".to_string(), 2, 1),
                ("Bone".to_string(), 2, 1),
                ("Edge".to_string(), 2, 1),
            ]
        );
        assert_eq!(
            attributed_qty(&conn),
            vec![(morning, 4), (evening_dated, 2)],
            "Apple+Edge belong to the morning time-only kill, Bone to the dated kill"
        );
    }

    /// After migration v53, removing an entry from the Imported Sources list
    /// (i.e. deleting the `imported_kill_sources` row) must NOT delete the
    /// imported drop data — it stays merged in the database permanently.
    #[test]
    fn removing_an_imported_source_keeps_its_merged_data() {
        let conn = setup();

        // Record a source + its aggregate rows, as import_kill_loot_database does.
        conn.execute(
            "INSERT INTO imported_kill_sources (source_label, display_name) VALUES ('friend.json', 'friend.json')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO imported_enemy_kills_agg (source_label, enemy_name, total_kills) VALUES ('friend.json', 'Goblin', 42)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO imported_enemy_kill_loot_agg (source_label, enemy_name, item_name, total_quantity, times_dropped)
             VALUES ('friend.json', 'Goblin', 'Gold Coin', 100, 30)",
            [],
        )
        .unwrap();

        // Remove the source from the list (what delete_imported_source does).
        conn.execute(
            "DELETE FROM imported_kill_sources WHERE source_label = 'friend.json'",
            [],
        )
        .unwrap();

        let kills: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(total_kills), 0) FROM imported_enemy_kills_agg WHERE enemy_name = 'Goblin'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            kills, 42,
            "imported kill aggregate should survive source removal"
        );

        let loot: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(total_quantity), 0) FROM imported_enemy_kill_loot_agg WHERE item_name = 'Gold Coin'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            loot, 100,
            "imported loot aggregate should survive source removal"
        );
    }

    /// Re-importing the same file after its source entry was removed replaces the
    /// orphaned rows (matched by `source_label`) rather than double-counting.
    #[test]
    fn reimport_after_removal_replaces_rather_than_doublecounts() {
        let conn = setup();

        conn.execute(
            "INSERT INTO imported_enemy_kills_agg (source_label, enemy_name, total_kills) VALUES ('friend.json', 'Goblin', 42)",
            [],
        )
        .unwrap();

        // A re-import clears prior rows for the same label first, then re-inserts.
        conn.execute(
            "DELETE FROM imported_enemy_kills_agg WHERE source_label = 'friend.json'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO imported_enemy_kills_agg (source_label, enemy_name, total_kills) VALUES ('friend.json', 'Goblin', 42)",
            [],
        )
        .unwrap();

        let kills: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(total_kills), 0) FROM imported_enemy_kills_agg WHERE enemy_name = 'Goblin'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kills, 42, "re-import should replace, not double-count");
    }

    /// A SQLite export written by `write_sqlite_export` round-trips back through
    /// `parse_sqlite_drop_data` with identical enemies, zones, kills, and loot —
    /// including a lootless enemy and the unknown-zone (NULL) bucket — and the
    /// written file is recognized as SQLite by header magic.
    #[test]
    fn sqlite_export_round_trips() {
        use super::{ExportedEnemy, ExportedLoot};

        let db_guard = TempDbGuard::new("glogger_sqlite_roundtrip");
        let path_str = db_guard.path().to_string_lossy().to_string();

        let original = vec![
            ExportedEnemy {
                enemy_name: "Sand Dog".to_string(),
                zone: Some("AreaDesert".to_string()),
                total_kills: 26,
                loot: vec![
                    ExportedLoot {
                        item_name: "Gold Nugget".into(),
                        total_quantity: 5,
                        times_dropped: 5,
                    },
                    ExportedLoot {
                        item_name: "Watercress".into(),
                        total_quantity: 2,
                        times_dropped: 2,
                    },
                ],
            },
            // Comma in the name (no CSV quoting here) + lootless + unknown zone.
            ExportedEnemy {
                enemy_name: "Late, Great Beast".to_string(),
                zone: None,
                total_kills: 10,
                loot: vec![],
            },
        ];

        super::write_sqlite_export(&path_str, &original).expect("write sqlite export");
        assert!(
            super::file_is_sqlite(&path_str),
            "written file should be detected as SQLite"
        );

        let parsed = super::parse_sqlite_drop_data(&path_str).expect("parse sqlite export");

        assert_eq!(parsed.len(), 2);

        let dog = parsed.iter().find(|e| e.enemy_name == "Sand Dog").unwrap();
        assert_eq!(dog.zone.as_deref(), Some("AreaDesert"));
        assert_eq!(dog.total_kills, 26);
        assert_eq!(dog.loot.len(), 2);
        // Loot comes back most-dropped first.
        assert_eq!(dog.loot[0].item_name, "Gold Nugget");
        assert_eq!(dog.loot[0].times_dropped, 5);

        let beast = parsed
            .iter()
            .find(|e| e.enemy_name == "Late, Great Beast")
            .unwrap();
        assert_eq!(beast.zone, None, "unknown zone round-trips as NULL/None");
        assert_eq!(beast.total_kills, 10);
        assert!(
            beast.loot.is_empty(),
            "lootless enemy survives with no loot rows"
        );
    }

    /// CSV parsing: groups rows by enemy, sums duplicate (enemy, item) rows,
    /// preserves an enemy that has kills but no loot row, and handles a
    /// comma-containing name (quoted field).
    #[test]
    fn parse_csv_groups_sums_and_keeps_lootless_enemy() {
        let csv = "enemy_name,total_kills,item_name,total_quantity,times_dropped,drop_rate\n\
                   Sand Dog,26,Gold Nugget,4,4,0.1538\n\
                   Sand Dog,26,Watercress,2,2,0.0769\n\
                   Sand Dog,26,Gold Nugget,1,1,0.0385\n\
                   \"Late, Great Beast\",10,,,,\n";
        let enemies = super::parse_drop_data(csv).expect("parse csv");
        assert_eq!(enemies.len(), 2);

        let sd = &enemies[0];
        assert_eq!(sd.enemy_name, "Sand Dog");
        assert_eq!(sd.total_kills, 26);
        let gold = sd
            .loot
            .iter()
            .find(|l| l.item_name == "Gold Nugget")
            .unwrap();
        assert_eq!(gold.total_quantity, 5, "duplicate item rows summed");
        assert_eq!(gold.times_dropped, 5);

        let beast = &enemies[1];
        assert_eq!(
            beast.enemy_name, "Late, Great Beast",
            "quoted comma name preserved"
        );
        assert_eq!(beast.total_kills, 10);
        assert!(
            beast.loot.is_empty(),
            "lootless enemy retained for its kill count"
        );
    }

    /// CSV parsing tolerates external spreadsheets: header aliases, any column
    /// order, and missing optional columns.
    #[test]
    fn parse_csv_accepts_header_aliases_any_order() {
        let csv = "kills,monster,drops,item,qty\n5,Goblin,3,Gold Coin,9\n";
        let enemies = super::parse_drop_data(csv).expect("parse aliased csv");
        assert_eq!(enemies.len(), 1);
        let g = &enemies[0];
        assert_eq!(g.enemy_name, "Goblin");
        assert_eq!(g.total_kills, 5);
        assert_eq!(g.loot.len(), 1);
        assert_eq!(g.loot[0].item_name, "Gold Coin");
        assert_eq!(g.loot[0].total_quantity, 9);
        assert_eq!(g.loot[0].times_dropped, 3);
    }

    /// Legacy JSON exports still import.
    #[test]
    fn parse_legacy_json_still_works() {
        let json = r#"{"format_version":1,"exported_at":"x","enemies":[{"enemy_name":"Goblin","total_kills":7,"loot":[{"item_name":"Gold Coin","total_quantity":3,"times_dropped":2}]}]}"#;
        let enemies = super::parse_drop_data(json).expect("parse json");
        assert_eq!(enemies.len(), 1);
        assert_eq!(enemies[0].enemy_name, "Goblin");
        assert_eq!(enemies[0].total_kills, 7);
        assert_eq!(enemies[0].loot[0].item_name, "Gold Coin");
        assert_eq!(enemies[0].loot[0].times_dropped, 2);
    }

    /// A CSV with no recognizable enemy column is a clear error, not a silent
    /// empty import.
    #[test]
    fn parse_csv_missing_enemy_column_errors() {
        let csv = "item,qty\nGold Coin,5\n";
        assert!(super::parse_drop_data(csv).is_err());
    }

    /// An Excel-style UTF-8 BOM prefix must not break header detection.
    #[test]
    fn parse_csv_tolerates_utf8_bom() {
        let csv = "\u{feff}enemy_name,total_kills,item_name,total_quantity,times_dropped\nGoblin,5,Gold Coin,9,3\n";
        let enemies = super::parse_drop_data(csv).expect("parse bom csv");
        assert_eq!(enemies.len(), 1);
        assert_eq!(enemies[0].enemy_name, "Goblin");
        assert_eq!(enemies[0].loot[0].item_name, "Gold Coin");
    }

    /// A raw per-loot-event log (one row per looted item, with a per-corpse
    /// `enemy_id`) is auto-detected and aggregated: distinct corpses = kills,
    /// distinct corpses per item = times_dropped, amounts summed = quantity.
    /// Non-loot rows are skipped, the display item column wins over an internal
    /// one, and leading/trailing whitespace in names is trimmed. (Shape mirrors a
    /// real third-party collection log.)
    #[test]
    fn parse_raw_event_log_aggregates_by_corpse() {
        let csv = "Item_Name,Item_Amount,log_event_description,item_name,enemy_id,enemy_name\n\
            Transport Security Card,1,Corpse loot,TransportSecurityCard,100, Elite Troll Trooper\n\
            Transport Security Card,1,Corpse loot,TransportSecurityCard,101, Elite Troll Trooper\n\
            Winter Court Greaves,1,Corpse loot,WinterCourtGreaves,101, Elite Troll Trooper\n\
            Cargo Deck Key,1,Corpse loot,CargoDeckKey,200,Troll Trooper\n\
            Troll Flesh,1,Harvest,TrollFlesh,200,Troll Trooper\n";
        let mut enemies = super::parse_drop_data(csv).expect("parse raw event log");
        enemies.sort_by(|a, b| a.enemy_name.cmp(&b.enemy_name));

        // Elite Troll Trooper: 2 distinct corpses (100, 101).
        let elite = &enemies[0];
        assert_eq!(elite.enemy_name, "Elite Troll Trooper");
        assert_eq!(elite.total_kills, 2);
        let tsc = elite
            .loot
            .iter()
            .find(|l| l.item_name == "Transport Security Card") // display name, not internal
            .expect("Transport Security Card");
        assert_eq!(tsc.times_dropped, 2);
        assert_eq!(tsc.total_quantity, 2);
        let greaves = elite
            .loot
            .iter()
            .find(|l| l.item_name == "Winter Court Greaves")
            .unwrap();
        assert_eq!(greaves.times_dropped, 1);

        // Troll Trooper: 1 corpse; the Harvest (non-loot) row is skipped, so it
        // adds neither a kill nor a Troll Flesh drop.
        let troll = &enemies[1];
        assert_eq!(troll.enemy_name, "Troll Trooper");
        assert_eq!(troll.total_kills, 1);
        assert_eq!(troll.loot.len(), 1);
        assert_eq!(troll.loot[0].item_name, "Cargo Deck Key");
    }

    /// Drop data is keyed by (monster, zone): the same monster name in two zones
    /// produces two independent entries with their own kills/drops. A raw log's
    /// `Zone` column drives this.
    #[test]
    fn parse_raw_event_log_splits_by_zone() {
        let csv = "Item_Name,Item_Amount,log_event_description,enemy_id,enemy_name,Zone\n\
            Cargo Deck Key,1,Corpse loot,200,Troll Trooper,AreaFaeRealm1\n\
            Cargo Deck Key,1,Corpse loot,201,Troll Trooper,AreaFaeRealm1\n\
            Troll Flesh,1,Corpse loot,300,Troll Trooper,AreaFaeRealm1Caves\n";
        let enemies = super::parse_drop_data(csv).expect("parse zoned raw log");
        assert_eq!(enemies.len(), 2, "same monster, two zones = two entries");

        let realm = enemies
            .iter()
            .find(|e| e.zone.as_deref() == Some("AreaFaeRealm1"))
            .expect("AreaFaeRealm1 entry");
        assert_eq!(realm.total_kills, 2); // corpses 200, 201
        assert_eq!(realm.loot[0].item_name, "Cargo Deck Key");
        assert_eq!(realm.loot[0].times_dropped, 2);

        let caves = enemies
            .iter()
            .find(|e| e.zone.as_deref() == Some("AreaFaeRealm1Caves"))
            .expect("AreaFaeRealm1Caves entry");
        assert_eq!(caves.total_kills, 1); // corpse 300
        assert_eq!(caves.loot[0].item_name, "Troll Flesh");
    }

    /// The aggregated CSV format round-trips a `zone` column; a blank zone cell
    /// becomes the unknown-zone bucket (None).
    #[test]
    fn parse_csv_aggregated_round_trips_zone() {
        let csv = "enemy_name,zone,total_kills,item_name,total_quantity,times_dropped\n\
            Goblin,AreaCave,10,Gold Coin,5,3\n\
            Goblin,,4,Rusty Sword,1,1\n";
        let enemies = super::parse_drop_data(csv).expect("parse zoned aggregated csv");
        assert_eq!(
            enemies.len(),
            2,
            "same monster, two zones (one unknown) = two entries"
        );

        let cave = enemies
            .iter()
            .find(|e| e.zone.as_deref() == Some("AreaCave"))
            .expect("AreaCave entry");
        assert_eq!(cave.total_kills, 10);
        assert_eq!(cave.loot[0].item_name, "Gold Coin");

        let unknown = enemies
            .iter()
            .find(|e| e.zone.is_none())
            .expect("unknown-zone entry");
        assert_eq!(unknown.total_kills, 4);
        assert_eq!(unknown.loot[0].item_name, "Rusty Sword");
    }
    #[test]
    fn rfc3339_kill_stored_as_space_contract_and_rescans_dedup() {
        let conn = setup();
        // An RFC3339 stamp normalizes on write: stored space-format.
        let id = record_test_kill(&conn, "T", "Dreva", "42", "2026-05-02T03:59:25.322+00:00")
            .expect("first insert lands");
        let stored: String = conn
            .query_row(
                "SELECT killed_at FROM enemy_kills WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "2026-05-02 03:59:25");
        // Rescans dedup no matter which family they arrive in — the key is
        // normalized before the NOT-EXISTS check, so both twins collapse.
        assert_eq!(
            record_test_kill(&conn, "T", "Dreva", "42", "2026-05-02T03:59:25.322+00:00"),
            None
        );
        assert_eq!(
            record_test_kill(&conn, "T", "Dreva", "42", "2026-05-02 03:59:25"),
            None
        );
    }

    /// Live-smoke for the read-time join (kept `#[ignore]`): runs the mine
    /// readers + a before/after SUM census against a real Release profile
    /// copy. Run explicitly with:
    /// `cargo test --lib live_smoke_join_on_release_copy -- --ignored --nocapture`.
    /// Resolves `%APPDATA%/glogger.Release/glogger.db` (override with
    /// `GLOGGER_SMOKE_PROFILE`); skips cleanly when absent so CI stays
    /// green. Copies db (+wal/shm siblings) to a temp dir — never touches
    /// the live file. `before.db` stays pre-migration (link-table census);
    /// `after.db` runs the full chain (v99 drops the table) then the join
    /// census. Commit-body numbers come from the printed census.
    #[test]
    #[ignore]
    fn live_smoke_join_on_release_copy() {
        let profile = std::env::var("GLOGGER_SMOKE_PROFILE").unwrap_or_else(|_| {
            let appdata = std::env::var("APPDATA").unwrap_or_default();
            format!("{appdata}/glogger.Release/glogger.db")
        });
        if !std::path::Path::new(&profile).exists() {
            eprintln!("smoke skipped: no profile copy at {profile} (set GLOGGER_SMOKE_PROFILE)");
            return;
        }
        let dir = temp_dir("glogger-join-smoke");
        // Sidecars keep SQLite's own suffix convention (`X.db-wal` next to
        // `X.db`) so either copy opens with its journal intact.
        for (src_name, before_name, after_name) in [
            ("glogger.db", "before.db", "after.db"),
            ("glogger.db-wal", "before.db-wal", "after.db-wal"),
            ("glogger.db-shm", "before.db-shm", "after.db-shm"),
        ] {
            let src = std::path::Path::new(&profile).with_file_name(src_name);
            if src.exists() {
                std::fs::copy(&src, dir.join(before_name)).unwrap();
                std::fs::copy(&src, dir.join(after_name)).unwrap();
            }
        }
        eprintln!("smoke copies staged under {}", dir.display());
        // Link-table SQL must stay opaque to the SQL-prepare gate (it runs
        // against the post-v99 schema where the table is gone): table name
        // via format!, never a static literal.
        let loot_table = "enemy_kill_loot";
        let before = Connection::open(dir.join("before.db")).unwrap();
        // Measurement-only scaffolding: the pre-migration copy has no
        // covering index, which turns the join-side EXISTS below quadratic.
        // The index changes no results; it is dropped before the copy is
        // removed. (The migrated copy gets the real one from v99.)
        before
            .execute(
                "CREATE INDEX IF NOT EXISTS idx_smoke_cover
                 ON item_transactions(character_name, server_name, from_entity_id, timestamp)",
                [],
            )
            .unwrap();
        let before_sum: std::collections::HashMap<String, i64> = before
            .prepare(&format!(
                "SELECT l.item_name, SUM(l.quantity) FROM {loot_table} l
                 JOIN enemy_kills k ON l.kill_id = k.id GROUP BY l.item_name"
            ))
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let before_space_sum: i64 = before
            .query_row(
                &format!(
                    "SELECT COALESCE(SUM(l.quantity), 0) FROM {loot_table} l
                     JOIN enemy_kills k ON l.kill_id = k.id
                     WHERE length(k.killed_at) > 8"
                ),
                [],
                |r| r.get(0),
            )
            .unwrap();
        let (space_kills, time_kills): (i64, i64) = before
            .query_row(
                "SELECT SUM(length(killed_at) > 8), SUM(length(killed_at) = 8) FROM enemy_kills",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        // B3 denominator exposure, as bounded aggregates (no per-kill loop):
        // kills vetoed under link semantics vs join semantics. Only kills
        // whose looted status flips AND that sit in a death window can move
        // the denominator.
        let join_on = kill_receipt_join_on("k", "it");
        let t_denom = std::time::Instant::now();
        let (denom_link, denom_join): (i64, i64) = before
            .query_row(
                &format!(
                    "SELECT
                     SUM(NOT EXISTS (SELECT 1 FROM character_deaths d
                      WHERE d.character_name = k.character_name AND d.server_name = k.server_name
                        AND d.died_at >= k.killed_at AND d.died_at <= datetime(k.killed_at, '+5 minutes')
                        AND NOT EXISTS (SELECT 1 FROM {loot_table} l WHERE l.kill_id = k.id))),
                     SUM(NOT EXISTS (SELECT 1 FROM character_deaths d
                      WHERE d.character_name = k.character_name AND d.server_name = k.server_name
                        AND d.died_at >= k.killed_at AND d.died_at <= datetime(k.killed_at, '+5 minutes')
                        AND NOT EXISTS (SELECT 1 FROM item_transactions it WHERE {join_on})))
                     FROM enemy_kills k"
                ),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        eprintln!(
            "smoke denominators: link={denom_link} join={denom_join} took={:?}",
            t_denom.elapsed()
        );
        // B1 twin exposure: duplicate ledger groups (same second, key,
        // entity) inside a space kill window, and the extra qty the join now
        // counts. Link rows for those groups collapsed them to one row each.
        let (twin_groups, twin_extra): (i64, i64) = before
            .query_row(
                &format!(
                    "SELECT COUNT(*), COALESCE(SUM((n - 1) * quantity), 0) FROM (
                       SELECT it.quantity, COUNT(*) n FROM item_transactions it
                        WHERE length(it.timestamp) > 8
                        GROUP BY it.timestamp, it.character_name, it.server_name,
                                 it.item_name, it.quantity, it.from_entity_id
                       HAVING COUNT(*) > 1 AND EXISTS (
                         SELECT 1 FROM enemy_kills k WHERE {join_on}))
                    "
                ),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        eprintln!("smoke twins: groups={twin_groups} extra-qty-now-counted={twin_extra}");
        // AFTER: migrate the second copy, prove the drop, run the readers.
        let after = Connection::open(dir.join("after.db")).unwrap();
        run_migrations(&after, None).unwrap();
        let loot_gone: bool = after
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'enemy_kill_loot')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(loot_gone, "v99 must drop the link table");
        let join_idx: bool = after
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'idx_item_tx_kill_join')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(join_idx, "v99 covering index must land");
        // Full census first, as ONE aggregate GROUP BY with the shared
        // predicate (no per-enemy loop cost); the reader sample below covers
        // correctness on bounded input.
        let t0 = std::time::Instant::now();
        let after_sum: std::collections::HashMap<String, i64> = after
            .prepare(&format!(
                "SELECT it.item_name, SUM(it.quantity) FROM enemy_kills k
                 CROSS JOIN item_transactions it ON {join_on} GROUP BY it.item_name"
            ))
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let elapsed = t0.elapsed();
        let kill_total: i64 = after
            .query_row("SELECT COUNT(*) FROM enemy_kills", [], |r| r.get(0))
            .unwrap();
        assert!(
            after_sum.values().sum::<i64>() > 0,
            "join attributes no loot on a live profile"
        );
        // Bounded reader exercise: a 20-enemy sample across zones proves the
        // Tauri-called readers run clean on live rows.
        let sample: Vec<(String, Option<String>)> = after
            .prepare(
                "SELECT enemy_name, zone FROM enemy_kills
                 GROUP BY enemy_name, zone ORDER BY COUNT(*) DESC LIMIT 20",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(!sample.is_empty(), "profile has no kills to smoke");
        let t_sample = std::time::Instant::now();
        for (enemy, zone) in &sample {
            let zf = ZoneFilter::from_stored(zone.clone());
            let kills = mine_total_kills(&after, enemy, &zf, &LoadoutFilter::All).unwrap();
            let loot = mine_loot_rows(&after, enemy, &zf, &LoadoutFilter::All).unwrap();
            eprintln!(
                "smoke sample: {enemy} zone={zone:?} kills={kills} items={}",
                loot.len()
            );
        }
        eprintln!(
            "smoke sample: 20-enemy reader exercise took {:?}",
            t_sample.elapsed()
        );
        // Drop-source reader shape (3c arm), guaranteed to fire: top three
        // attributed items from the census above.
        let mut top: Vec<(&String, &i64)> = after_sum.iter().collect();
        top.sort_by_key(|(_, q)| **q);
        top.reverse();
        assert!(top.len() >= 3, "census too thin for drop-source exercise");
        for (item, _) in top.iter().take(3) {
            let sources: Vec<(String, i64)> = after
                .prepare(&format!(
                    "SELECT k.enemy_name, SUM(it.quantity) FROM enemy_kills k
                     JOIN item_transactions it ON {join_on}
                     WHERE (it.item_name = ?1) GROUP BY k.enemy_name, k.zone"
                ))
                .unwrap()
                .query_map([item], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            assert!(
                !sources.is_empty(),
                "drop-source shape finds no source for {item}"
            );
            eprintln!("smoke drop-source: {item} sources={}", sources.len());
        }
        let plan: Vec<String> = after
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT it.item_name FROM enemy_kills k
                 JOIN item_transactions it ON {join_on} WHERE k.enemy_name = ?1"
            ))
            .unwrap()
            .query_map(["x"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        // Printed census: paste into the commit body per design section 10.
        eprintln!("smoke profile: {profile}");
        eprintln!("smoke kills: total={kill_total} space={space_kills} time-only={time_kills}");
        eprintln!(
            "smoke before: items={} grand={} space-grand={}",
            before_sum.len(),
            before_sum.values().sum::<i64>(),
            before_space_sum
        );
        eprintln!(
            "smoke after: items={} grand={} census-query={elapsed:?}",
            after_sum.len(),
            after_sum.values().sum::<i64>(),
        );
        let mut keys: Vec<&String> = before_sum.keys().chain(after_sum.keys()).collect();
        keys.sort();
        keys.dedup();
        let mut deltas: Vec<(&String, i64, i64)> = keys
            .into_iter()
            .map(|k| {
                (
                    k,
                    before_sum.get(k).copied().unwrap_or(0),
                    after_sum.get(k).copied().unwrap_or(0),
                )
            })
            .collect();
        deltas.sort_by_key(|(_, b, a)| (b - a).abs());
        deltas.reverse();
        for (item, b, a) in deltas.iter().take(15) {
            eprintln!("smoke delta: {item}: {b} -> {a} (d={})", a - b);
        }
        for detail in &plan {
            eprintln!("smoke plan: {detail}");
        }
    }

    // ── Combat session summary tests ───────────────────────────────────────

    #[allow(clippy::too_many_arguments)] // mirrors the receipt row columns + conn
    fn insert_session_receipt(
        conn: &Connection,
        character: &str,
        server: &str,
        entity: Option<&str>,
        ts: &str,
        item: &str,
        quantity: i64,
        context: &str,
    ) {
        conn.execute(
            "INSERT INTO item_transactions (timestamp, character_name, server_name, item_name, quantity, context, source, from_entity_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'chat_status', ?7)",
            rusqlite::params![ts, character, server, item, quantity, context, entity],
        )
        .unwrap();
    }

    fn insert_session_death(conn: &Connection, character: &str, server: &str, ts: &str) {
        conn.execute(
            "INSERT INTO character_deaths (character_name, server_name, died_at, killer_name, killing_ability, health_damage)
             VALUES (?1, ?2, ?3, 'Killer', 'Claw 9', 100)",
            rusqlite::params![character, server, ts],
        )
        .unwrap();
    }

    fn insert_named_kill(
        conn: &Connection,
        character: &str,
        server: &str,
        enemy: &str,
        entity: &str,
        ts: &str,
    ) -> Option<i64> {
        record_enemy_kill(
            conn, character, server, enemy, entity, "Claw 9", 100, 0, None, ts,
        )
        .unwrap()
    }

    #[test]
    fn combat_session_summary_partitions_three_buckets_and_replays_are_stable() {
        let conn = setup();
        let start = "2026-11-17 12:00:00";
        let end = "2026-11-17 12:40:00";

        // Kill A: two same-item receipts (both attributed to A).
        record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00").unwrap();
        // Kill B: one receipt (attributed to B).
        insert_named_kill(&conn, "T", "Dreva", "Goblin", "43", "2026-11-17 12:10:00").unwrap();
        // Kill C: lootless, no death.
        insert_named_kill(&conn, "T", "Dreva", "Slime", "50", "2026-11-17 12:20:00").unwrap();
        // Kill D: lootless, followed by a same-identity death (vetoed).
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "Vetoed Mob",
            "51",
            "2026-11-17 12:30:00",
        )
        .unwrap();
        insert_session_death(&conn, "T", "Dreva", "2026-11-17 12:35:00");

        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 12:01:00",
            "Salad",
            2,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 12:02:00",
            "Salad",
            3,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("43"),
            "2026-11-17 12:11:00",
            "Bone",
            1,
            "loot",
        );

        // Unattributed receipts: unknown entity (group kill) and NULL entity.
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("99"),
            "2026-11-17 12:15:00",
            "Mystery",
            4,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            None,
            "2026-11-17 12:16:00",
            "Dropped",
            1,
            "loot",
        );

        // Non-loot context, zero quantity, and out-of-window receipts never count.
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 12:03:00",
            "Vendor Sale",
            2,
            "inventory",
        );
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 12:04:00",
            "Zero Stack",
            0,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 11:59:59",
            "Early",
            5,
            "loot",
        );

        // Other identity rows in the same window never leak into this session.
        insert_named_kill(
            &conn,
            "Other",
            "Dreva",
            "Other Mob",
            "77",
            "2026-11-17 12:05:00",
        )
        .unwrap();
        insert_named_kill(
            &conn,
            "T",
            "OtherServer",
            "Other Server Mob",
            "78",
            "2026-11-17 12:06:00",
        )
        .unwrap();
        insert_session_receipt(
            &conn,
            "Other",
            "Dreva",
            Some("77"),
            "2026-11-17 12:05:30",
            "Other Item",
            9,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "OtherServer",
            Some("78"),
            "2026-11-17 12:06:30",
            "Server Item",
            9,
            "loot",
        );

        let summary =
            combat_session_summary_impl(&conn, "T", "Dreva", start, end).expect("summary");
        assert_eq!(summary.total_kills, 4);
        assert_eq!(summary.kills_with_loot, 2);
        assert_eq!(summary.kills_without_loot, 1);
        assert_eq!(summary.vetoed_kills, 1);
        assert_eq!(
            summary.kills_with_loot + summary.kills_without_loot + summary.vetoed_kills,
            summary.total_kills,
            "kill buckets must partition the session denominator"
        );
        let attributed: Vec<_> = summary
            .attributed_loot
            .iter()
            .map(|l| (l.item_name.as_str(), l.quantity, l.receipts, l.kills))
            .collect();
        assert_eq!(
            attributed,
            vec![("Salad", 5, 2, 1), ("Bone", 1, 1, 1)],
            "attributed loot sums receipts and counts distinct kills"
        );
        let unattributed: Vec<_> = summary
            .unattributed_receipts
            .iter()
            .map(|r| (r.item_name.as_str(), r.quantity, r.receipts))
            .collect();
        assert_eq!(
            unattributed,
            vec![("Mystery", 4, 1), ("Dropped", 1, 1)],
            "receipts without a matching session kill stay separate"
        );
        let lootless: Vec<_> = summary
            .lootless_kills
            .iter()
            .map(|k| (k.enemy_name.as_str(), k.killed_at.as_str()))
            .collect();
        assert_eq!(lootless, vec![("Slime", "2026-11-17 12:20:00")]);

        // Kill rescan replay: re-inserting an existing kill changes nothing.
        assert_eq!(
            record_test_kill(&conn, "T", "Dreva", "42", "2026-11-17 12:00:00"),
            None
        );
        assert_eq!(
            insert_named_kill(&conn, "T", "Dreva", "Goblin", "43", "2026-11-17 12:10:00"),
            None
        );
        let after_replay =
            combat_session_summary_impl(&conn, "T", "Dreva", start, end).expect("summary");
        assert_eq!(
            format!("{summary:?}"),
            format!("{after_replay:?}"),
            "replaying kills must not change any bucket"
        );
    }

    #[test]
    fn combat_session_summary_vetoes_only_lootless_kills_with_forward_death_within_five_minutes() {
        let conn = setup();
        let start = "2026-11-17 12:00:00";
        let end = "2026-11-17 14:00:00";

        // Looted kill followed by death: loot proves the corpse was reached.
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "Looted Mob",
            "42",
            "2026-11-17 12:00:00",
        )
        .unwrap();
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 12:01:00",
            "Bone",
            1,
            "loot",
        );
        insert_session_death(&conn, "T", "Dreva", "2026-11-17 12:02:00");

        // Inclusive 5-minute forward veto.
        insert_named_kill(&conn, "T", "Dreva", "At Limit", "60", "2026-11-17 13:00:00").unwrap();
        insert_session_death(&conn, "T", "Dreva", "2026-11-17 13:05:00");
        // Death one second past the window: not vetoed.
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "Past Limit",
            "61",
            "2026-11-17 13:10:00",
        )
        .unwrap();
        insert_session_death(&conn, "T", "Dreva", "2026-11-17 13:15:01");
        // Death before the kill: forward-only, not vetoed.
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "After Death",
            "62",
            "2026-11-17 13:20:00",
        )
        .unwrap();
        insert_session_death(&conn, "T", "Dreva", "2026-11-17 13:19:59");
        // Death for another server/character never vetoes.
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "Other Server Death",
            "63",
            "2026-11-17 13:30:00",
        )
        .unwrap();
        insert_session_death(&conn, "T", "OtherServer", "2026-11-17 13:35:00");
        insert_session_death(&conn, "Other", "Dreva", "2026-11-17 13:35:00");

        let summary =
            combat_session_summary_impl(&conn, "T", "Dreva", start, end).expect("summary");
        assert_eq!(summary.total_kills, 5);
        assert_eq!(summary.kills_with_loot, 1);
        assert_eq!(summary.vetoed_kills, 1, "only At Limit is vetoed");
        assert_eq!(summary.kills_without_loot, 3);
        let lootless: Vec<_> = summary
            .lootless_kills
            .iter()
            .map(|k| k.enemy_name.as_str())
            .collect();
        assert_eq!(
            lootless,
            vec!["Other Server Death", "After Death", "Past Limit"],
            "newest lootless kills first; death-before, past-limit and other-identity stay counted"
        );
    }

    #[test]
    fn combat_session_summary_scopes_identity_and_window_bounds() {
        let conn = setup();
        let start = "2026-11-17 12:00:00";
        let end = "2026-11-17 12:10:00";

        // Inclusive start and end kills with receipts on the same boundaries.
        insert_named_kill(&conn, "T", "Dreva", "Start Mob", "42", start).unwrap();
        insert_session_receipt(&conn, "T", "Dreva", Some("42"), start, "Salad", 1, "loot");
        insert_named_kill(&conn, "T", "Dreva", "End Mob", "43", end).unwrap();
        insert_session_receipt(&conn, "T", "Dreva", Some("43"), end, "Bone", 1, "loot");

        // Outside the session window: excluded from kills and receipts. The
        // Late receipt is within End Mob's 30-minute join window but after the
        // session end bound, so it belongs to no bucket.
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "Before Window",
            "44",
            "2026-11-17 11:59:59",
        )
        .unwrap();
        insert_named_kill(
            &conn,
            "T",
            "Dreva",
            "After Window",
            "45",
            "2026-11-17 12:10:01",
        )
        .unwrap();
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("44"),
            "2026-11-17 11:59:59",
            "Outside",
            1,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("43"),
            "2026-11-17 12:10:01",
            "Late",
            7,
            "loot",
        );

        // Same entity id/timestamp on another character or server stays out.
        insert_named_kill(&conn, "Other", "Dreva", "Other Char", "42", start).unwrap();
        insert_named_kill(&conn, "T", "OtherServer", "Other Server", "42", start).unwrap();
        insert_session_receipt(
            &conn,
            "Other",
            "Dreva",
            Some("42"),
            start,
            "Other Item",
            2,
            "loot",
        );
        insert_session_receipt(
            &conn,
            "T",
            "OtherServer",
            Some("42"),
            start,
            "Server Item",
            2,
            "loot",
        );

        let summary =
            combat_session_summary_impl(&conn, "T", "Dreva", start, end).expect("summary");
        assert_eq!(summary.total_kills, 2);
        assert_eq!(summary.kills_with_loot, 2);
        assert_eq!(summary.kills_without_loot, 0);
        assert_eq!(summary.vetoed_kills, 0);
        let attributed: Vec<_> = summary
            .attributed_loot
            .iter()
            .map(|l| (l.item_name.as_str(), l.quantity, l.kills))
            .collect();
        assert_eq!(
            attributed,
            vec![("Bone", 1, 1), ("Salad", 1, 1)],
            "tie on quantity sorts by item name; other identities excluded"
        );
        assert!(summary.unattributed_receipts.is_empty());

        // Inverted windows return an empty summary, never an error.
        let inverted =
            combat_session_summary_impl(&conn, "T", "Dreva", end, start).expect("inverted");
        assert_eq!(inverted.total_kills, 0);
        assert!(inverted.attributed_loot.is_empty());
        assert!(inverted.unattributed_receipts.is_empty());
        assert!(inverted.lootless_kills.is_empty());

        // Empty bounds or identity are caller errors.
        assert!(combat_session_summary_impl(&conn, "T", "Dreva", "", end).is_err());
        assert!(combat_session_summary_impl(&conn, "T", "Dreva", start, "").is_err());
        assert!(combat_session_summary_impl(&conn, "", "Dreva", start, end).is_err());
        assert!(combat_session_summary_impl(&conn, "T", "", start, end).is_err());
    }

    #[test]
    fn combat_session_summary_attributed_query_uses_covering_join_index() {
        let conn = setup();
        let start = "2026-11-17 12:00:00";
        let end = "2026-11-17 12:40:00";
        insert_named_kill(&conn, "T", "Dreva", "Mob", "42", "2026-11-17 12:00:00").unwrap();
        insert_session_receipt(
            &conn,
            "T",
            "Dreva",
            Some("42"),
            "2026-11-17 12:01:00",
            "Salad",
            1,
            "loot",
        );
        for i in 0..300 {
            insert_session_receipt(
                &conn,
                "T",
                "Dreva",
                Some("99"),
                &format!("2026-11-{:02} 12:01:00", (i % 27) + 1),
                "Filler",
                1,
                "loot",
            );
        }
        let sql = combat_session_attributed_loot_sql();
        let plan: Vec<String> = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(rusqlite::params!["T", "Dreva", start, end], |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(
            plan.iter().any(|p| p.contains("idx_item_tx_kill_join")),
            "attributed loot query must seek idx_item_tx_kill_join, got {plan:?}"
        );
        let summary =
            combat_session_summary_impl(&conn, "T", "Dreva", start, end).expect("summary");
        assert_eq!(summary.total_kills, 1);
        assert_eq!(summary.kills_with_loot, 1);
        assert_eq!(summary.attributed_loot.len(), 1);
        assert_eq!(summary.attributed_loot[0].item_name, "Salad");
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `kill_tracking` IPC payload shapes derive `specta::Type` so
// `src/types/killTracking.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test kill_tracking_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<EnemyLootDrop>()
        .register::<EnemyKillStats>()
        .register::<BossKillRow>()
        .register::<ItemDropSource>()
        .register::<EnemySearchResult>()
        .register::<ItemSearchResult>()
        .register::<HarvestSearchResult>()
        .register::<ImportSummary>()
        .register::<ImportedSource>()
        .register::<ExtractDetail>()
        .register::<EnemyHarvestStat>()
        .register::<EnemyHarvestStats>()
        .register::<CombatSessionAttributedLoot>()
        .register::<CombatSessionUnattributedReceipt>()
        .register::<CombatSessionLootlessKill>()
        .register::<CombatSessionSummary>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/killTracking.specta.ts` must equal
    /// what `export_bindings` derives from the `kill_tracking` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test kill_tracking_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_kill_tracking_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/killTracking.specta.ts",
        );
        if std::env::var("OVERWRITE_BINDINGS").is_ok() {
            std::fs::write(path, &fresh).expect("bindings write failed");
            return;
        }
        let checked_in = std::fs::read_to_string(path).expect("checked-in specta bindings missing");
        assert_eq!(
            checked_in, fresh,
            "specta bindings drift: regenerate with OVERWRITE_BINDINGS=1",
        );
    }
}
