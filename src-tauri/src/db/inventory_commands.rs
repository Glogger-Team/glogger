use super::DbPool;
use serde::{Deserialize, Serialize};
/// Tauri commands for inventory report import and querying
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, Runtime, State};

// ── JSON Deserialization Structs (match game's Storage export format: Export Storage as JSON in Settings → VIP) ───────────

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StorageReport {
    pub character: String,
    pub server_name: String,
    pub timestamp: String,
    pub report: String,
    #[allow(dead_code)]
    pub report_version: u32,
    pub items: Vec<StorageItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StorageItem {
    #[serde(rename = "TypeID")]
    pub type_id: i64,
    #[serde(default)]
    pub storage_vault: String,
    pub stack_size: i64,
    pub value: Option<f64>,
    pub name: String,
    pub pet_husbandry_state: Option<String>,
    pub is_in_inventory: Option<bool>,
    pub is_crafted: Option<bool>,
    pub crafter: Option<String>,
    pub rarity: Option<String>,
    pub slot: Option<String>,
    pub level: Option<i64>,
    #[serde(rename = "TSysPowers")]
    pub tsys_powers: Option<Vec<TsysPower>>,
    #[serde(rename = "TSysImbuePower")]
    pub tsys_imbue_power: Option<String>,
    #[serde(rename = "TSysImbuePowerTier")]
    pub tsys_imbue_power_tier: Option<i64>,
    pub durability: Option<f64>,
    pub craft_points: Option<i64>,
    pub uses_remaining: Option<i64>,
    pub transmute_count: Option<i64>,
    pub attuned_to: Option<String>,
    #[serde(default)]
    pub is_augmented: Option<bool>,
    #[serde(default)]
    pub dye_count: Option<i64>,
    #[serde(default)]
    pub inscription: Option<String>,
    #[serde(default)]
    pub inscriber: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TsysPower {
    pub tier: i64,
    pub power: String,
}

// ── Command Response Types ───────────────────────────────────────────────────

#[derive(Serialize, specta::Type)]
pub struct InventoryImportResult {
    pub character_name: String,
    pub server_name: String,
    pub snapshot_timestamp: String,
    #[specta(type = u32)]
    pub items_imported: usize,
    pub was_duplicate: bool,
}

#[derive(Serialize, specta::Type)]
pub struct InventorySnapshotSummary {
    #[specta(type = u32)]
    pub id: i64,
    pub character_name: String,
    pub server_name: String,
    pub snapshot_timestamp: String,
    pub import_date: String,
    #[specta(type = u32)]
    pub item_count: i64,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotItem {
    #[specta(type = u32)]
    pub id: i64,
    #[specta(type = u32)]
    pub type_id: i64,
    pub storage_vault: String,
    pub is_in_inventory: bool,
    #[specta(type = u32)]
    pub stack_size: i64,
    pub value: Option<f64>,
    pub item_name: String,
    pub rarity: Option<String>,
    pub slot: Option<String>,
    #[specta(type = Option<u32>)]
    pub level: Option<i64>,
    pub is_crafted: bool,
    pub crafter: Option<String>,
    pub durability: Option<f64>,
    #[specta(type = Option<u32>)]
    pub craft_points: Option<i64>,
    #[specta(type = Option<u32>)]
    pub uses_remaining: Option<i64>,
    #[specta(type = Option<u32>)]
    pub transmute_count: Option<i64>,
    pub attuned_to: Option<String>,
    pub tsys_powers: Option<String>,
    pub tsys_imbue_power: Option<String>,
    #[specta(type = Option<u32>)]
    pub tsys_imbue_power_tier: Option<i64>,
    pub pet_husbandry_state: Option<String>,
    pub is_augmented: Option<bool>,
    #[specta(type = Option<u32>)]
    pub dye_count: Option<i64>,
    pub inscription: Option<String>,
    pub inscriber: Option<String>,
}

#[derive(Serialize, specta::Type)]
pub struct InventorySummary {
    #[specta(type = u32)]
    pub total_items: i64,
    #[specta(type = u32)]
    pub total_stacks: i64,
    pub total_value: f64,
    #[specta(type = u32)]
    pub unique_items: i64,
    #[specta(type = std::collections::HashMap<String, u32>)]
    pub items_by_vault: HashMap<String, i64>,
    #[specta(type = std::collections::HashMap<String, u32>)]
    pub items_by_rarity: HashMap<String, i64>,
}

/// One item row from the latest inventory snapshot of a given character,
/// used by the cross-character storage search.
#[derive(Serialize, specta::Type)]
pub struct CrossCharacterItem {
    pub character_name: String,
    pub server_name: String,
    pub item_name: String,
    pub storage_vault: String,
    pub is_in_inventory: bool,
    #[specta(type = u32)]
    pub stack_size: i64,
    #[specta(type = u32)]
    pub type_id: i64,
    pub rarity: Option<String>,
    pub value: Option<f64>,
}

// ── Commands ─────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn import_inventory_report<R: Runtime>(
    db: State<'_, DbPool>,
    app: AppHandle<R>,
    file_path: String,
) -> Result<InventoryImportResult, String>
where
    AppHandle<R>: Emitter<R>,
{
    let (result, history_written) = import_inventory_report_internal_with_history(&db, &file_path)?;
    if history_written {
        app.emit("game-state-updated", vec!["item_quantity_history"])
            .ok();
    }
    Ok(result)
}

/// Internal import logic, callable without Tauri State wrapper (test helper).
#[cfg(test)]
pub fn import_inventory_report_internal(
    db: &DbPool,
    file_path: &str,
) -> Result<InventoryImportResult, String> {
    import_inventory_report_internal_with_history(db, file_path).map(|(result, _)| result)
}

/// Internal import logic plus whether this call wrote/repaired item history
/// (fresh imports and duplicate repairs emit invalidation; complete duplicate
/// polls do neither).
pub(crate) fn import_inventory_report_internal_with_history(
    db: &DbPool,
    file_path: &str,
) -> Result<(InventoryImportResult, bool), String> {
    // 1. Read file
    let raw_json =
        std::fs::read_to_string(file_path).map_err(|e| format!("Failed to read file: {e}"))?;

    // 2. Deserialize
    let mut report: StorageReport = serde_json::from_str(&raw_json)
        .map_err(|e| format!("Failed to parse inventory report: {e}"))?;
    report.character = report.character.trim().to_string();
    report.server_name = report.server_name.trim().to_string();

    // 3. Validate report type
    if report.report != "Storage" {
        return Err(format!(
            "Wrong report type: expected \"Storage\", got \"{}\"",
            report.report
        ));
    }

    // 3b. Reject placeholder reports from the game's extra-report bug:
    // "???" name or missing character name. Name-only: StorageReport
    // carries no race field, so the race half cannot apply here.
    if report.character.trim().is_empty() || report.character.trim() == "???" {
        return Err(format!(
            "Skipping placeholder inventory report (character {:?})",
            report.character
        ));
    }

    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;

    // 4. Begin transaction
    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    let result = (|| -> Result<(InventoryImportResult, bool), String> {
        // 5. Insert snapshot (skip duplicates)
        // Identity keys store trimmed (TODO 55): report values are
        // game-generated but the unique key and every resolver compare
        // against trimmed names, so padding must not fork identity.
        let character_name = report.character.trim();
        let server_name = report.server_name.trim();
        conn.execute(
            "INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(character_name, server_name, snapshot_timestamp) DO NOTHING",
            rusqlite::params![
                character_name,
                server_name,
                report.timestamp,
                raw_json,
            ],
        ).map_err(|e| format!("Failed to store storage report: {e}"))?;
        let snapshot_changes = conn.changes();
        let inserted_snapshot_id = conn.last_insert_rowid();
        super::character_identity::reconcile_planner_character(&conn, character_name, None)
            .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;

        // 6. Check if insert created a new row. Duplicates still refresh the
        // four v81 detail columns: already-imported reports predate them, so
        // their rows exist with NULLs. Re-import is the backfill path — update
        // existing rows when the file carries values (per-item overwrite, so
        // re-importing an older export after a newer one can only fill NULLs
        // when the older file omits the keys via serde default).
        // Ordinal matching: (type_id, vault) is not unique — a vault can hold
        // several identical stacks. Match the Nth file entry to the Nth stored
        // row (ordered by id), so differing details land on their own rows.
        if snapshot_changes == 0 {
            let snapshot_id: i64 = conn
                .query_row(
                    "SELECT id FROM character_item_snapshots WHERE character_name = ?1 AND server_name = ?2 AND snapshot_timestamp = ?3",
                    rusqlite::params![character_name, server_name, report.timestamp],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Failed to locate existing storage report: {e}"))?;
            // Ordinal guard: file order is assumed to match stored id order
            // per (type_id, vault) group. If a group diverged (rows deleted /
            // re-inserted out of order), blind ordinal writes would silently
            // mistag twin stacks — so verify counts first and skip divergent
            // groups. Count skew is the detectable symptom; intra-group
            // reorder with equal counts is accepted (import path preserves
            // order, and no writer reorders within a group).
            let mut file_counts: std::collections::HashMap<(i64, &str), i64> =
                std::collections::HashMap::new();
            for item in &report.items {
                *file_counts
                    .entry((item.type_id, item.storage_vault.as_str()))
                    .or_insert(0) += 1;
            }
            let mut count_stmt = conn
                .prepare(
                    "SELECT type_id, storage_vault, COUNT(*) FROM character_snapshot_items
                     WHERE item_snapshot_id = ?1 GROUP BY type_id, storage_vault",
                )
                .map_err(|e| format!("Failed to prepare ordinal guard: {e}"))?;
            let stored_counts: std::collections::HashMap<(i64, String), i64> = count_stmt
                .query_map([snapshot_id], |r| {
                    Ok((
                        (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|e| format!("Failed to read ordinal guard counts: {e}"))?
                .collect::<rusqlite::Result<_>>()
                .map_err(|e| format!("Failed to read ordinal guard counts: {e}"))?;
            let mut divergent: std::collections::HashSet<(i64, String)> =
                std::collections::HashSet::new();
            for ((type_id, vault), n) in &file_counts {
                let stored = stored_counts
                    .get(&(*type_id, vault.to_string()))
                    .copied()
                    .unwrap_or(0);
                // No debug_assert: divergence is a runtime condition the
                // regression test below exercises deliberately (debug builds
                // would trip the assert). Detection = this skip + eprintln.
                if stored != *n {
                    eprintln!(
                        "[inventory] ordinal guard: skipping divergent group ({type_id}, {vault}): file={n} stored={stored}"
                    );
                    divergent.insert((*type_id, vault.to_string()));
                }
            }
            let mut backfill_stmt = conn
                .prepare(
                    "UPDATE character_snapshot_items
                     SET is_augmented = COALESCE(is_augmented, ?1),
                         dye_count = COALESCE(dye_count, ?2),
                         inscription = COALESCE(inscription, ?3),
                         inscriber = COALESCE(inscriber, ?4),
                         rarity = COALESCE(rarity, ?9)
                     WHERE id = (
                         SELECT id FROM character_snapshot_items
                         WHERE item_snapshot_id = ?5 AND type_id = ?6 AND storage_vault = ?7
                         ORDER BY id LIMIT 1 OFFSET ?8
                     )",
                )
                .map_err(|e| format!("Failed to prepare detail backfill: {e}"))?;
            let mut ordinals: std::collections::HashMap<(i64, String), i64> =
                std::collections::HashMap::new();
            let mut items_imported = 0usize;
            for item in &report.items {
                let key = (item.type_id, item.storage_vault.clone());
                // Divergent groups fail the count guard above — skip without
                // consuming an ordinal so surviving groups stay aligned.
                if divergent.contains(&key) {
                    continue;
                }
                let ordinal = ordinals.entry(key).or_insert(0);
                let offset = *ordinal;
                *ordinal += 1;
                items_imported += backfill_stmt
                    .execute(rusqlite::params![
                        item.is_augmented,
                        item.dye_count,
                        item.inscription,
                        item.inscriber,
                        snapshot_id,
                        item.type_id,
                        item.storage_vault,
                        offset,
                        item.rarity.as_deref(),
                    ])
                    .map_err(|e| format!("Failed to backfill item {}: {e}", item.name))?;
            }
            // A same-timestamp re-import can be the first file carrying
            // rarity for legacy storage rows. Fill only NULL storage values,
            // pairing by the same synthetic instance id the seed writer used.
            conn.execute(
                "WITH snap AS (
                    SELECT storage_vault, type_id, item_name, rarity,
                           ROW_NUMBER() OVER (PARTITION BY item_snapshot_id ORDER BY id) AS rn
                      FROM character_snapshot_items
                     WHERE item_snapshot_id = ?3 AND storage_vault != '' AND is_in_inventory = 0
                 )
                 UPDATE game_state_storage AS gss
                    SET rarity = (
                        SELECT snap.rarity FROM snap
                         WHERE snap.rn = -gss.instance_id
                           AND snap.storage_vault = gss.vault_key
                           AND snap.type_id IS gss.item_type_id
                           AND snap.item_name = gss.item_name
                           AND snap.rarity IS NOT NULL
                    )
                  WHERE gss.character_name = ?1 AND gss.server_name = ?2
                    AND gss.rarity IS NULL
                    AND EXISTS (
                        SELECT 1 FROM snap
                         WHERE snap.rn = -gss.instance_id
                           AND snap.storage_vault = gss.vault_key
                           AND snap.type_id IS gss.item_type_id
                           AND snap.item_name = gss.item_name
                           AND snap.rarity IS NOT NULL
                    )",
                rusqlite::params![report.character, report.server_name, snapshot_id],
            )
            .map_err(|e| format!("Failed to backfill storage rarity: {e}"))?;

            let history_written =
                if crate::db::item_quantity_history_commands::item_history_snapshot_exists(
                    &conn,
                    character_name,
                    server_name,
                    &report.timestamp,
                )
                .map_err(|e| format!("Failed to check item quantity history: {e}"))?
                {
                    // Complete history already recorded (the 10s report poll
                    // re-imports the same snapshot): skip the full repair scan.
                    false
                } else {
                    crate::db::item_quantity_history_commands::record_item_history_from_snapshot(
                        &conn,
                        character_name,
                        server_name,
                        &report.timestamp,
                        snapshot_id,
                    )
                    .map_err(|e| format!("Failed to record item quantity history: {e}"))?;
                    true
                };

            return Ok((
                InventoryImportResult {
                    character_name: report.character.clone(),
                    server_name: report.server_name.clone(),
                    snapshot_timestamp: report.timestamp.clone(),
                    items_imported,
                    was_duplicate: true,
                },
                history_written,
            ));
        }

        let snapshot_id = inserted_snapshot_id;

        // 7. Batch insert items
        let mut item_stmt = conn.prepare(
            "INSERT INTO character_snapshot_items (
                item_snapshot_id, type_id, storage_vault, is_in_inventory,
                stack_size, value, item_name, rarity, slot, level,
                is_crafted, crafter, durability, craft_points, uses_remaining,
                transmute_count, attuned_to, tsys_powers, tsys_imbue_power,
                tsys_imbue_power_tier, pet_husbandry_state,
                is_augmented, dye_count, inscription, inscriber
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)"
        ).map_err(|e| format!("Failed to prepare item insert: {e}"))?;

        let mut items_imported = 0usize;
        for item in &report.items {
            let is_inv = item.is_in_inventory.unwrap_or(false);
            let is_crafted = item.is_crafted.unwrap_or(false);

            // Serialize TSysPowers to JSON string if present
            let tsys_powers_json = item
                .tsys_powers
                .as_ref()
                .map(|powers| serde_json::to_string(powers).unwrap_or_default());

            items_imported += item_stmt
                .execute(rusqlite::params![
                    snapshot_id,
                    item.type_id,
                    item.storage_vault,
                    is_inv,
                    item.stack_size,
                    item.value,
                    item.name,
                    item.rarity,
                    item.slot,
                    item.level,
                    is_crafted,
                    item.crafter,
                    item.durability,
                    item.craft_points,
                    item.uses_remaining,
                    item.transmute_count,
                    item.attuned_to,
                    tsys_powers_json,
                    item.tsys_imbue_power,
                    item.tsys_imbue_power_tier,
                    item.pet_husbandry_state,
                    item.is_augmented,
                    item.dye_count,
                    item.inscription,
                    item.inscriber,
                ])
                .map_err(|e| format!("Failed to insert item {}: {e}", item.name))?;
        }

        // 7b. Record absolute item quantity history for this report snapshot
        let raw_history_items: Vec<(String, Option<i64>, i64, bool)> = report
            .items
            .iter()
            .map(|item| {
                (
                    item.name.clone(),
                    Some(item.type_id),
                    item.stack_size,
                    item.is_in_inventory.unwrap_or(false),
                )
            })
            .collect();
        crate::db::item_quantity_history_commands::record_item_report_items(
            &conn,
            character_name,
            server_name,
            &report.timestamp,
            &raw_history_items,
            crate::db::item_quantity_history_commands::SNAPSHOT_IMPORT,
        )
        .map_err(|e| format!("Failed to record item quantity history: {e}"))?;

        // 8. Seed game_state_storage from this snapshot
        conn.execute(
            "DELETE FROM game_state_storage WHERE character_name = ?1 AND server_name = ?2",
            rusqlite::params![report.character, report.server_name],
        )
        .map_err(|e| format!("Failed to clear storage: {e}"))?;

        let mut storage_query = conn
            .prepare(
                "SELECT storage_vault, type_id, item_name, stack_size, rarity
             FROM character_snapshot_items
             WHERE item_snapshot_id = ?1 AND storage_vault != '' AND is_in_inventory = 0
             ORDER BY id",
            )
            .map_err(|e| format!("Failed to prepare storage query: {e}"))?;

        let mut storage_insert = conn.prepare(
            "INSERT INTO game_state_storage (character_name, server_name, vault_key, instance_id, item_name, item_type_id, stack_size, rarity, last_confirmed_at, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'snapshot')"
        ).map_err(|e| format!("Failed to prepare storage insert: {e}"))?;

        let storage_rows: Vec<(String, i64, String, i64, Option<String>)> = storage_query
            .query_map(rusqlite::params![snapshot_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|e| format!("Failed to query storage items: {e}"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| format!("Failed to read storage item rows: {e}"))?;

        let now = jiff::Timestamp::now()
            .strftime("%Y-%m-%d %H:%M:%S")
            .to_string();
        for (i, (vault_key, type_id, item_name, stack_size, rarity)) in
            storage_rows.iter().enumerate()
        {
            let synthetic_id = -(i as i64 + 1);
            storage_insert
                .execute(rusqlite::params![
                    report.character,
                    report.server_name,
                    vault_key,
                    synthetic_id,
                    item_name,
                    type_id,
                    stack_size,
                    rarity.as_deref(),
                    now,
                ])
                .map_err(|e| format!("Failed to insert storage item: {e}"))?;
        }

        // 9. Seed game_state_inventory from this snapshot (inventory items only).
        // Clear snapshot rows plus legacy `source = 'log'` rows: those are
        // Player.log-era placeholders (no live writer since the log went
        // dark; login already clears them), and source-unfiltered readers
        // would otherwise sum a stale log row with its fresh snapshot twin.
        conn.execute(
            "DELETE FROM game_state_inventory WHERE character_name = ?1 AND server_name = ?2 AND source IN ('snapshot', 'log')",
            rusqlite::params![report.character, report.server_name],
        ).map_err(|e| format!("Failed to clear inventory: {e}"))?;

        let mut inv_query = conn
            .prepare(
                "SELECT type_id, item_name, stack_size
             FROM character_snapshot_items
             WHERE item_snapshot_id = ?1 AND is_in_inventory = 1",
            )
            .map_err(|e| format!("Failed to prepare inventory query: {e}"))?;

        let mut inv_insert = conn.prepare(
            "INSERT INTO game_state_inventory (character_name, server_name, instance_id, item_name, item_type_id, stack_size, last_confirmed_at, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'snapshot')
             ON CONFLICT(character_name, server_name, instance_id) DO UPDATE SET
                item_name = excluded.item_name,
                item_type_id = excluded.item_type_id,
                stack_size = excluded.stack_size,
                last_confirmed_at = excluded.last_confirmed_at,
                source = 'snapshot'"
        ).map_err(|e| format!("Failed to prepare inventory insert: {e}"))?;

        let inv_rows: Vec<(i64, String, i64)> = inv_query
            .query_map(rusqlite::params![snapshot_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| format!("Failed to query inventory items: {e}"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| format!("Failed to read inventory item rows: {e}"))?;

        // Use negative synthetic IDs offset from storage to avoid collisions
        let inv_offset = storage_rows.len() as i64;
        for (i, (type_id, item_name, stack_size)) in inv_rows.iter().enumerate() {
            let synthetic_id = -(inv_offset + i as i64 + 1);
            inv_insert
                .execute(rusqlite::params![
                    report.character,
                    report.server_name,
                    synthetic_id,
                    item_name,
                    type_id,
                    stack_size,
                    now,
                ])
                .map_err(|e| format!("Failed to insert inventory item: {e}"))?;
        }

        Ok((
            InventoryImportResult {
                character_name: report.character.clone(),
                server_name: report.server_name.clone(),
                snapshot_timestamp: report.timestamp.clone(),
                items_imported,
                was_duplicate: false,
            },
            true,
        ))
    })();

    // 8. Commit (a dropped `Transaction` rolls back on any earlier `?`)
    let (value, history_written) = result?;
    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;

    Ok((value, history_written))
}

#[tauri::command]
pub fn get_inventory_snapshots(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: Option<String>,
) -> Result<Vec<InventorySnapshotSummary>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let (sql, params): (&str, Vec<Box<dyn rusqlite::types::ToSql>>) = if let Some(ref server) =
        server_name
    {
        (
            "SELECT cis.id, cis.character_name, cis.server_name, cis.snapshot_timestamp,
                    datetime(cis.import_date) as import_date,
                    (SELECT COUNT(*) FROM character_snapshot_items WHERE item_snapshot_id = cis.id) as item_count
             FROM character_item_snapshots cis
             WHERE cis.character_name = ?1 AND cis.server_name = ?2
             ORDER BY cis.snapshot_timestamp DESC",
            vec![
                Box::new(character_name.clone()) as Box<dyn rusqlite::types::ToSql>,
                Box::new(server.clone()),
            ],
        )
    } else {
        (
            "SELECT cis.id, cis.character_name, cis.server_name, cis.snapshot_timestamp,
                    datetime(cis.import_date) as import_date,
                    (SELECT COUNT(*) FROM character_snapshot_items WHERE item_snapshot_id = cis.id) as item_count
             FROM character_item_snapshots cis
             WHERE cis.character_name = ?1
             ORDER BY cis.snapshot_timestamp DESC",
            vec![Box::new(character_name.clone()) as Box<dyn rusqlite::types::ToSql>],
        )
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |row| {
            Ok(InventorySnapshotSummary {
                id: row.get(0)?,
                character_name: row.get(1)?,
                server_name: row.get(2)?,
                snapshot_timestamp: row.get(3)?,
                import_date: row.get(4)?,
                item_count: row.get(5)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_items(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotItem>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT id, type_id, storage_vault, is_in_inventory, stack_size, value,
                item_name, rarity, slot, level, is_crafted, crafter, durability,
                craft_points, uses_remaining, transmute_count, attuned_to,
                tsys_powers, tsys_imbue_power, tsys_imbue_power_tier, pet_husbandry_state,
                is_augmented, dye_count, inscription, inscriber
         FROM character_snapshot_items
         WHERE item_snapshot_id = ?1
         ORDER BY item_name",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotItem {
                id: row.get(0)?,
                type_id: row.get(1)?,
                storage_vault: row.get(2)?,
                is_in_inventory: row.get(3)?,
                stack_size: row.get(4)?,
                value: row.get(5)?,
                item_name: row.get(6)?,
                rarity: row.get(7)?,
                slot: row.get(8)?,
                level: row.get(9)?,
                is_crafted: row.get(10)?,
                crafter: row.get(11)?,
                durability: row.get(12)?,
                craft_points: row.get(13)?,
                uses_remaining: row.get(14)?,
                transmute_count: row.get(15)?,
                attuned_to: row.get(16)?,
                tsys_powers: row.get(17)?,
                tsys_imbue_power: row.get(18)?,
                tsys_imbue_power_tier: row.get(19)?,
                pet_husbandry_state: row.get(20)?,
                is_augmented: row.get(21)?,
                dye_count: row.get(22)?,
                inscription: row.get(23)?,
                inscriber: row.get(24)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_inventory_summary(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<InventorySummary, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    // Get aggregate stats
    let (total_stacks, total_items, total_value, unique_items): (i64, i64, f64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(stack_size), 0),
                COALESCE(SUM(COALESCE(value, 0) * stack_size), 0),
                COUNT(DISTINCT type_id)
         FROM character_snapshot_items
         WHERE item_snapshot_id = ?1",
            [snapshot_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| format!("Failed to query summary: {e}"))?;

    // Items by vault
    let mut vault_stmt = conn
        .prepare(
            "SELECT CASE WHEN is_in_inventory THEN 'Inventory'
                     WHEN storage_vault = '' THEN 'Unknown'
                     ELSE storage_vault END as vault,
                SUM(stack_size)
         FROM character_snapshot_items
         WHERE item_snapshot_id = ?1
         GROUP BY vault
         ORDER BY vault",
        )
        .map_err(|e| format!("Failed to prepare vault query: {e}"))?;

    let mut items_by_vault = HashMap::new();
    let vault_rows = vault_stmt
        .query_map([snapshot_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("Vault query failed: {e}"))?;

    for row in vault_rows {
        let (vault, count) = row.map_err(|e| format!("Failed to read vault row: {e}"))?;
        items_by_vault.insert(vault, count);
    }

    // Items by rarity
    let mut rarity_stmt = conn
        .prepare(
            "SELECT COALESCE(rarity, 'Common'), SUM(stack_size)
         FROM character_snapshot_items
         WHERE item_snapshot_id = ?1
         GROUP BY COALESCE(rarity, 'Common')
         ORDER BY COALESCE(rarity, 'Common')",
        )
        .map_err(|e| format!("Failed to prepare rarity query: {e}"))?;

    let mut items_by_rarity = HashMap::new();
    let rarity_rows = rarity_stmt
        .query_map([snapshot_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("Rarity query failed: {e}"))?;

    for row in rarity_rows {
        let (rarity, count) = row.map_err(|e| format!("Failed to read rarity row: {e}"))?;
        items_by_rarity.insert(rarity, count);
    }

    Ok(InventorySummary {
        total_items,
        total_stacks,
        total_value,
        unique_items,
        items_by_vault,
        items_by_rarity,
    })
}

/// Return every item from the *latest* inventory snapshot of every character,
/// optionally scoped to a single server. Powers the "search all characters"
/// storage lookup — each row carries the owning character so the frontend can
/// group matches by item and show who has it and where.
#[tauri::command]
pub fn get_all_character_items(
    db: State<'_, DbPool>,
    server_name: Option<String>,
) -> Result<Vec<CrossCharacterItem>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    // `latest` picks, per (character, server), the snapshot with the newest
    // timestamp. The unique (character, server, timestamp) constraint guarantees
    // that MAX(timestamp) maps to exactly one snapshot row, so no duplicates.
    let mut stmt = conn
        .prepare(
            "WITH latest AS (
                SELECT cis.id, cis.character_name, cis.server_name
                FROM character_item_snapshots cis
                WHERE (?1 IS NULL OR cis.server_name = ?1)
                  AND cis.snapshot_timestamp = (
                      SELECT MAX(c2.snapshot_timestamp)
                      FROM character_item_snapshots c2
                      WHERE c2.character_name = cis.character_name
                        AND c2.server_name = cis.server_name
                  )
            )
            SELECT l.character_name, l.server_name, i.item_name, i.storage_vault,
                   i.is_in_inventory, i.stack_size, i.type_id, i.rarity, i.value
            FROM latest l
            JOIN character_snapshot_items i ON i.item_snapshot_id = l.id
            ORDER BY i.item_name, l.character_name",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map(rusqlite::params![server_name], |row| {
            Ok(CrossCharacterItem {
                character_name: row.get(0)?,
                server_name: row.get(1)?,
                item_name: row.get(2)?,
                storage_vault: row.get(3)?,
                is_in_inventory: row.get(4)?,
                stack_size: row.get(5)?,
                type_id: row.get(6)?,
                rarity: row.get(7)?,
                value: row.get(8)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// Migrated in-memory DB wrapped in the app's pool type. Shared-cache
    /// memory URI so `reads` and `writes` hit the same DB. Unique name per
    /// call keeps tests isolated.
    fn pool() -> DbPool {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let mk = |query_only: bool| {
            r2d2_sqlite::SqliteConnectionManager::file(format!(
                "file:inventory_details_test_{n}?mode=memory&cache=shared"
            ))
            .with_init(move |conn| {
                if query_only {
                    conn.execute_batch(
                        "PRAGMA journal_mode=WAL;
                         PRAGMA busy_timeout=5000;
                         PRAGMA synchronous=NORMAL;
                         PRAGMA foreign_keys=ON;
                         PRAGMA query_only=ON;",
                    )
                } else {
                    conn.execute_batch(
                        "PRAGMA journal_mode=WAL;
                         PRAGMA busy_timeout=5000;
                         PRAGMA synchronous=NORMAL;
                         PRAGMA foreign_keys=ON;",
                    )
                }
            })
        };
        let writes = r2d2::Pool::builder()
            .max_size(1)
            .build(mk(false))
            .expect("writes pool");
        let reads = r2d2::Pool::builder()
            .max_size(2)
            .build(mk(true))
            .expect("reads pool");
        let conn = writes.get().expect("conn");
        run_migrations(&conn, None).expect("migrations");
        drop(conn);
        DbPool::from_pools(reads, writes)
    }

    const FIXTURE: &str =
        "../test_data/inventory/completeState/TestPlayer_Dreva_items_2026-04-14-15-57-59Z.json";

    #[test]
    fn import_records_item_quantity_history_and_reimport_is_idempotent() {
        let db = pool();
        let (first, first_history) =
            import_inventory_report_internal_with_history(&db, FIXTURE).expect("import fixture");
        assert!(!first.was_duplicate);
        assert!(first_history, "fresh import writes item history");
        {
            let conn = db.get().expect("read conn");
            let (names, snapshot_total, inventory_total, storage_total): (i64, i64, i64, i64) =
                conn.query_row(
                    "SELECT COUNT(DISTINCT item_name), SUM(stack_size),
                            SUM(CASE WHEN is_in_inventory != 0 THEN stack_size ELSE 0 END),
                            SUM(CASE WHEN is_in_inventory = 0 THEN stack_size ELSE 0 END)
                     FROM character_snapshot_items",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .expect("snapshot aggregates");
            let (hist_rows, hist_total, hist_inventory, hist_storage): (i64, i64, i64, i64) = conn
                .query_row(
                    "SELECT COUNT(*), SUM(total_count), SUM(inventory_count), SUM(storage_count)
                     FROM item_quantity_history
                     WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'
                       AND snapshot_type = 'import'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .expect("item history aggregates");
            assert_eq!(hist_rows, names);
            assert_eq!(hist_total, snapshot_total);
            assert_eq!(hist_inventory, inventory_total);
            assert_eq!(hist_storage, storage_total);
        }
        let (duplicate, duplicate_history) =
            import_inventory_report_internal_with_history(&db, FIXTURE).expect("duplicate import");
        assert!(duplicate.was_duplicate);
        assert!(
            !duplicate_history,
            "complete duplicate poll does not rewrite/emit history"
        );
        {
            let conn = db.get().expect("read conn");
            let rows_after: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM item_quantity_history
                     WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                    [],
                    |row| row.get(0),
                )
                .expect("history count after duplicate");
            let names: i64 = conn
                .query_row(
                    "SELECT COUNT(DISTINCT item_name) FROM character_snapshot_items",
                    [],
                    |row| row.get(0),
                )
                .expect("distinct names");
            assert_eq!(rows_after, names, "re-import is idempotent");
        }
        // Remove the marker and history rows to simulate a partial pre-history
        // snapshot: duplicate import must repair and report history_written.
        {
            let conn = db.get_write().expect("write conn");
            conn.execute_batch(
                "DELETE FROM item_quantity_history_snapshots;
                 DELETE FROM item_quantity_history;",
            )
            .expect("clear history");
        }
        let (repaired, repaired_history) =
            import_inventory_report_internal_with_history(&db, FIXTURE)
                .expect("repair duplicate import");
        assert!(repaired.was_duplicate);
        assert!(repaired_history, "missing marker triggers history repair");
        let conn = db.get().expect("read conn");
        let repaired_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM item_quantity_history
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| row.get(0),
            )
            .expect("history count after repair");
        assert!(repaired_rows > 0);
    }

    #[test]
    fn import_persists_dropped_storage_fields_from_fixture() {
        let db = pool();
        let result = import_inventory_report_internal(&db, FIXTURE).expect("import fixture");
        assert!(!result.was_duplicate);

        let conn = db.get_write().expect("write conn");
        // Fixture counts: IsAugmented 8, DyeCount 4, Inscription 1, Inscriber 1.
        let (aug, dye, insc, inscr): (i64, i64, i64, i64) = conn
            .query_row(
                "SELECT COUNT(*) FILTER (WHERE is_augmented IS NOT NULL),
                        COUNT(*) FILTER (WHERE dye_count IS NOT NULL),
                        COUNT(*) FILTER (WHERE inscription IS NOT NULL),
                        COUNT(*) FILTER (WHERE inscriber IS NOT NULL)
                 FROM character_snapshot_items",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("field counts");
        assert_eq!(
            (aug, dye, insc, inscr),
            (8, 4, 1, 1),
            "dropped fields populated"
        );

        // Spot-check values on a known augmented row.
        let (name, aug_flag): (String, Option<bool>) = conn
            .query_row(
                "SELECT item_name, is_augmented FROM character_snapshot_items WHERE type_id = 21803",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("augmented row");
        assert_eq!(aug_flag, Some(true), "IsAugmented round-trips on {name}");

        let (inscription, inscriber): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT inscription, inscriber FROM character_snapshot_items WHERE type_id = 56109",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("inscribed row");
        assert_eq!(inscription.as_deref(), Some("Limited 3/11"));
        assert_eq!(inscriber.as_deref(), Some("Deradon"));

        drop(conn);

        // DyeCount spot-check via a second read connection (drops the write guard).
        // Type 41344 has two rows (valued in NPC_Kib + valueless without vault);
        // scope to the vault or query_row returns whichever SQLite yields first.
        let conn = db.get().expect("read conn");
        let dye: Option<i64> = conn
            .query_row(
                "SELECT dye_count FROM character_snapshot_items WHERE type_id = 41344 AND storage_vault = 'NPC_Kib'",
                [],
                |row| row.get(0),
            )
            .expect("dye row");
        assert_eq!(dye, Some(1));
    }

    #[test]
    fn import_propagates_rarity_into_game_state_storage() {
        let db = pool();

        let result = import_inventory_report_internal(&db, FIXTURE).expect("import fixture");
        assert!(!result.was_duplicate);

        let conn = db.get().expect("read conn");
        let snapshot_id: i64 = conn
            .query_row(
                "SELECT id FROM character_item_snapshots
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| row.get(0),
            )
            .expect("item snapshot row");

        // The writer enumerates this exact filtered SELECT (ORDER BY id)
        // globally: instance_id = -(i + 1). Mirror that global row number,
        // and assert every storage row pairs, or the mismatch check is
        // vacuous.
        let (joined, storage_rows, mismatches): (i64, i64, i64) = conn
            .query_row(
                "WITH snap AS (
                    SELECT storage_vault, type_id, item_name, rarity,
                           ROW_NUMBER() OVER (ORDER BY id) AS rn
                    FROM character_snapshot_items
                    WHERE item_snapshot_id = ?1 AND storage_vault != '' AND is_in_inventory = 0
                 ), paired AS (
                    SELECT gss.rarity AS stored, snap.rarity AS snapshotted
                    FROM game_state_storage AS gss
                    JOIN snap ON snap.storage_vault = gss.vault_key
                             AND snap.type_id = gss.item_type_id
                             AND snap.item_name = gss.item_name
                             AND snap.rn = -gss.instance_id
                    WHERE gss.character_name = 'TestPlayer' AND gss.server_name = 'Dreva'
                 )
                 SELECT (SELECT COUNT(*) FROM paired),
                        (SELECT COUNT(*) FROM game_state_storage
                          WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'),
                        (SELECT COUNT(*) FROM paired
                          WHERE COALESCE(stored, '<null>') != COALESCE(snapshotted, '<null>'))",
                [snapshot_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("rarity comparison");
        assert_eq!(
            joined, storage_rows,
            "every storage row pairs with its snapshot row"
        );
        assert_eq!(
            mismatches, 0,
            "every storage row carries its snapshot rarity"
        );

        let (rared, legendary): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*) FILTER (WHERE rarity IS NOT NULL),
                        COUNT(*) FILTER (WHERE rarity = 'Legendary')
                 FROM game_state_storage
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("rarity counts");
        assert!(rared > 0, "fixture has rare storage items");
        assert!(legendary > 0, "fixture has legendary storage items");

        let spot: String = conn
            .query_row(
                "SELECT rarity FROM game_state_storage
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'
                   AND vault_key = 'Saddlebag' AND item_name = 'Acidic Hand Drum'
                   AND item_type_id = 54002",
                [],
                |row| row.get(0),
            )
            .expect("fixture spot row");
        assert_eq!(spot, "Uncommon", "fixture rarity survives into storage");
    }

    #[test]
    fn import_clears_legacy_log_inventory_rows() {
        // Legacy `source = 'log'` placeholders are Player.log-era rows with
        // no live writer; a fresh snapshot must not leave them beside their
        // snapshot twins for source-unfiltered readers to sum twice.
        let db = pool();
        db.get_write()
            .expect("write conn")
            .execute(
                "INSERT INTO game_state_inventory
                 (character_name, server_name, instance_id, item_name, stack_size, last_confirmed_at, source)
                 VALUES ('TestPlayer', 'Dreva', 1, 'Stale Sword', 1, '2026-01-01 00:00:00', 'log')",
                [],
            )
            .expect("seed stale log row");
        let result = import_inventory_report_internal(&db, FIXTURE).expect("import fixture");
        assert!(!result.was_duplicate);
        let conn = db.get().expect("read conn");
        let log_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM game_state_inventory
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva' AND source = 'log'",
                [],
                |row| row.get(0),
            )
            .expect("log row count");
        assert_eq!(log_rows, 0, "stale log rows cleared by snapshot import");
        let snap_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM game_state_inventory
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva' AND source = 'snapshot'",
                [],
                |row| row.get(0),
            )
            .expect("snapshot row count");
        assert!(snap_rows > 0, "snapshot baseline seeded");
    }

    #[test]
    fn manual_use_style_json_round_trips_new_fields() {
        let db = pool();
        let dir = std::env::temp_dir().join(format!(
            "inv_details_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("TestChar_Dreva_items_2026-01-01-00-00-00Z.json");
        std::fs::write(
            &path,
            r#"{"Character":"TestChar","ServerName":"Dreva","Timestamp":"2026-01-01 00:00:00","Report":"Storage","ReportVersion":1,"Items":[
                {"TypeID":1,"StorageVault":"Vault","StackSize":1,"Value":10,"Name":"Plain Sword","IsAugmented":true,"DyeCount":2,"Inscription":"Hi","Inscriber":"Bob"},
                {"TypeID":2,"StorageVault":"","StackSize":5,"Value":1,"Name":"Plain Dagger"}
            ]}"#,
        )
        .expect("write report");
        let result =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("import");
        assert_eq!(result.items_imported, 2);

        let conn = db.get().expect("read conn");
        let (aug, dye, insc, inscr): (Option<bool>, Option<i64>, Option<String>, Option<String>) =
            conn.query_row(
                "SELECT is_augmented, dye_count, inscription, inscriber FROM character_snapshot_items WHERE type_id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("new fields");
        assert_eq!((aug, dye), (Some(true), Some(2)));
        assert_eq!(insc.as_deref(), Some("Hi"));
        assert_eq!(inscr.as_deref(), Some("Bob"));
        // Omitted fields stay NULL.
        let (aug2, dye2): (Option<bool>, Option<i64>) = conn
            .query_row(
                "SELECT is_augmented, dye_count FROM character_snapshot_items WHERE type_id = 2",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("null fields");
        assert_eq!((aug2, dye2), (None, None));
    }
    #[test]
    fn duplicate_import_backfills_v81_detail_columns() {
        // Major-1 regression: v81 adds nullable columns to rows that already
        // exist (imported before the migration). Re-importing the same file
        // hits ON CONFLICT DO NOTHING; the duplicate path must still refresh
        // the four columns (fill-only) so the backfill is reachable.
        let db = pool();
        let result = import_inventory_report_internal(&db, FIXTURE).expect("import");
        assert!(!result.was_duplicate);
        // Simulate a pre-v81 row: NULL out the columns on one known item.
        let conn = db.get_write().expect("write conn");
        conn.execute(
            "UPDATE character_snapshot_items SET is_augmented = NULL, dye_count = NULL, inscription = NULL, inscriber = NULL WHERE type_id = 21803",
            [],
        )
        .expect("null out row");
        drop(conn);
        // Re-import the same file: duplicate path runs the backfill.
        let result = import_inventory_report_internal(&db, FIXTURE).expect("re-import");
        assert!(result.was_duplicate);
        let conn = db.get().expect("read conn");
        let aug: Option<bool> = conn
            .query_row(
                "SELECT is_augmented FROM character_snapshot_items WHERE type_id = 21803",
                [],
                |row| row.get(0),
            )
            .expect("aug row");
        assert_eq!(
            aug,
            Some(true),
            "duplicate re-import must restore is_augmented"
        );
    }

    #[test]
    fn duplicate_import_backfill_never_clobbers_newer_values() {
        // Fill-only semantics: re-importing an OLDER export after a newer one
        // populated the columns must not overwrite with NULLs or stale values.
        // The backfill UPDATE uses COALESCE per column, so NULLs in the file
        // (serde default for omitted keys) leave existing values alone.
        let db = pool();
        let result = import_inventory_report_internal(&db, FIXTURE).expect("import");
        assert!(!result.was_duplicate);
        // Stale file: same timestamp would be needed for the duplicate path,
        // so write a variant report with the same timestamp but the detail
        // keys omitted (simulates an older export that never carried them).
        let dir = std::env::temp_dir().join(format!(
            "inv_stale_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(FIXTURE).expect("read fixture"))
                .expect("parse fixture");
        let mut stripped = raw.clone();
        if let Some(items) = stripped.get_mut("Items").and_then(|v| v.as_array_mut()) {
            for item in items.iter_mut() {
                if let Some(obj) = item.as_object_mut() {
                    obj.remove("IsAugmented");
                    obj.remove("DyeCount");
                    obj.remove("Inscription");
                    obj.remove("Inscriber");
                }
            }
        }
        // Same character/server/timestamp → duplicate path.
        let path = dir.join("TestPlayer_Dreva_items_2026-04-14-15-57-59Z.json");
        std::fs::write(&path, serde_json::to_string(&stripped).expect("serialize"))
            .expect("write stripped");
        let result =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("re-import");
        assert!(result.was_duplicate);
        // The known augmented row must survive the stripped re-import.
        let conn = db.get().expect("read conn");
        let aug: Option<bool> = conn
            .query_row(
                "SELECT is_augmented FROM character_snapshot_items WHERE type_id = 21803",
                [],
                |row| row.get(0),
            )
            .expect("aug row");
        assert_eq!(
            aug,
            Some(true),
            "stale re-import must not clobber is_augmented"
        );
    }
    #[test]
    fn duplicate_import_backfill_preserves_newer_non_null_values() {
        // Fill-only both directions: a re-imported file with CONFLICTING
        // non-NULL values must not overwrite the stored (newer) values.
        // The UPDATE uses COALESCE(existing, incoming) per column.
        let db = pool();
        let result = import_inventory_report_internal(&db, FIXTURE).expect("import");
        assert!(!result.was_duplicate);
        // Newer truth lands first: row 21803 (IsAugmented=true in fixture)
        // marked unaugmented; row 56109 (Inscription "Limited 3/11" in
        // fixture) marked with a newer inscription.
        let conn = db.get_write().expect("write conn");
        conn.execute(
            "UPDATE character_snapshot_items SET is_augmented = 0 WHERE type_id = 21803",
            [],
        )
        .expect("plant newer aug");
        conn.execute(
            "UPDATE character_snapshot_items SET inscription = 'Newer' WHERE type_id = 56109",
            [],
        )
        .expect("plant newer inscription");
        drop(conn);
        // Re-import: stored values must win over conflicting file values.
        let result = import_inventory_report_internal(&db, FIXTURE).expect("re-import");
        assert!(result.was_duplicate);
        let conn = db.get().expect("read conn");
        let aug: Option<bool> = conn
            .query_row(
                "SELECT is_augmented FROM character_snapshot_items WHERE type_id = 21803",
                [],
                |row| row.get(0),
            )
            .expect("aug row");
        assert_eq!(aug, Some(false), "stored FALSE must beat incoming TRUE");
        let insc: Option<String> = conn
            .query_row(
                "SELECT inscription FROM character_snapshot_items WHERE type_id = 56109",
                [],
                |row| row.get(0),
            )
            .expect("inscription row");
        assert_eq!(
            insc.as_deref(),
            Some("Newer"),
            "stored inscription must beat incoming 'Limited 3/11'"
        );
    }
    #[test]
    fn duplicate_import_backfill_matches_ordinals_within_vault() {
        // Two identical stacks in one vault must each receive their own
        // entry's details — not both receive the first entry's values.
        let db = pool();
        let dir = std::env::temp_dir().join(format!(
            "inv_dupes_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("T_Dreva_items_2026-01-01-00-00-00Z.json");
        std::fs::write(
            &path,
            r#"{"Character":"T","ServerName":"Dreva","Timestamp":"2026-01-01 00:00:00","Report":"Storage","ReportVersion":1,"Items":[
                {"TypeID":9,"StorageVault":"V","StackSize":1,"Value":1,"Name":"Twin","IsAugmented":true},
                {"TypeID":9,"StorageVault":"V","StackSize":1,"Value":1,"Name":"Twin","IsAugmented":false}
            ]}"#,
        )
        .expect("write report");
        let r =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("import");
        assert_eq!(r.items_imported, 2, "one row per entry, in order");
        // Simulate pre-v81 rows: NULL the columns, re-import to backfill.
        let conn = db.get_write().expect("write conn");
        conn.execute(
            "UPDATE character_snapshot_items SET is_augmented = NULL",
            [],
        )
        .expect("null out");
        drop(conn);
        let r =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("re-import");
        assert!(r.was_duplicate);
        let conn = db.get().expect("read conn");
        let vals: Vec<Option<bool>> = {
            let mut stmt = conn
                .prepare("SELECT is_augmented FROM character_snapshot_items ORDER BY id")
                .expect("stmt");
            stmt.query_map([], |row| row.get(0))
                .expect("rows")
                .collect::<Result<_, _>>()
                .expect("collect rows")
        };
        assert_eq!(
            vals,
            vec![Some(true), Some(false)],
            "Nth entry fills Nth row"
        );
    }

    #[test]
    fn duplicate_import_backfill_skips_divergent_group() {
        // Ordinal guard: a group whose stored count diverges from the file
        // (e.g. a row deleted out of band) must be skipped, not silently
        // mistagged onto the wrong twin.
        let db = pool();
        let dir = std::env::temp_dir().join(format!(
            "inv_diverge_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("T_Dreva_items_2026-01-01-00-00-00Z.json");
        std::fs::write(
            &path,
            r#"{"Character":"T","ServerName":"Dreva","Timestamp":"2026-01-01 00:00:00","Report":"Storage","ReportVersion":1,"Items":[
                {"TypeID":9,"StorageVault":"V","StackSize":1,"Value":1,"Name":"Twin","IsAugmented":true},
                {"TypeID":9,"StorageVault":"V","StackSize":1,"Value":1,"Name":"Twin","IsAugmented":false}
            ]}"#,
        )
        .expect("write report");
        import_inventory_report_internal(&db, path.to_str().expect("path")).expect("import");
        // Corrupt the group: NULL the columns, then delete one twin so
        // stored (1) != file (2).
        let conn = db.get_write().expect("write conn");
        conn.execute(
            "UPDATE character_snapshot_items SET is_augmented = NULL",
            [],
        )
        .expect("null out");
        conn.execute(
            "DELETE FROM character_snapshot_items WHERE id = (SELECT MIN(id) FROM character_snapshot_items)",
            [],
        )
        .expect("delete one twin");
        drop(conn);
        let r =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("re-import");
        assert!(r.was_duplicate);
        assert_eq!(
            r.items_imported, 0,
            "divergent group must be skipped entirely"
        );
        let conn = db.get().expect("read conn");
        let vals: Vec<Option<bool>> = {
            let mut stmt = conn
                .prepare("SELECT is_augmented FROM character_snapshot_items ORDER BY id")
                .expect("stmt");
            stmt.query_map([], |row| row.get(0))
                .expect("rows")
                .collect::<Result<_, _>>()
                .expect("collect rows")
        };
        assert_eq!(
            vals,
            vec![None],
            "surviving twin must stay NULL, not mistagged"
        );
    }

    #[test]
    fn duplicate_import_backfill_fills_null_rarity_without_clobbering() {
        let db = pool();
        let dir = std::env::temp_dir().join(format!(
            "inv_rarity_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("T_Dreva_items_2026-01-01-00-00-00Z.json");
        std::fs::write(
            &path,
            r#"{"Character":"T","ServerName":"Dreva","Timestamp":"2026-01-01 00:00:00","Report":"Storage","ReportVersion":1,"Items":[
                {"TypeID":9,"StorageVault":"V","StackSize":1,"Value":1,"Name":"NullRarity","Rarity":"Rare"},
                {"TypeID":10,"StorageVault":"V","StackSize":1,"Value":1,"Name":"KeptRarity","Rarity":"Epic"}
            ]}"#,
        )
        .expect("write report");
        import_inventory_report_internal(&db, path.to_str().expect("path")).expect("import");
        {
            let conn = db.get_write().expect("write conn");
            conn.execute("UPDATE character_snapshot_items SET rarity = NULL", [])
                .expect("null rarity");
            conn.execute(
                "UPDATE character_snapshot_items SET rarity = 'Uncommon' WHERE item_name = 'KeptRarity'",
                [],
            )
            .expect("seed non-null rarity");
        }
        let r =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("re-import");
        assert!(r.was_duplicate);
        let conn = db.get().expect("read conn");
        let rows: Vec<(String, Option<String>)> = conn
            .prepare("SELECT item_name, rarity FROM character_snapshot_items ORDER BY item_name")
            .expect("stmt")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("collect rows");
        assert_eq!(
            rows,
            vec![
                ("KeptRarity".to_string(), Some("Uncommon".to_string())),
                ("NullRarity".to_string(), Some("Rare".to_string())),
            ],
            "duplicate import fills NULL rarity but never overwrites a known value"
        );
    }

    #[test]
    fn duplicate_import_refills_storage_rarity_by_instance() {
        let db = pool();
        let dir = std::env::temp_dir().join(format!(
            "inv_storage_rarity_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("T_Dreva_items_2026-01-01-00-00-00Z.json");
        std::fs::write(
            &path,
            r#"{"Character":"T","ServerName":"Dreva","Timestamp":"2026-01-01 00:00:00","Report":"Storage","ReportVersion":1,"Items":[
                {"TypeID":9,"StorageVault":"V","StackSize":1,"Value":1,"Name":"EpicStack","Rarity":"Epic"},
                {"TypeID":10,"StorageVault":"V","StackSize":1,"Value":1,"Name":"KeptStack","Rarity":"Legendary"}
            ]}"#,
        )
        .expect("write report");
        import_inventory_report_internal(&db, path.to_str().expect("path")).expect("import");
        {
            let conn = db.get_write().expect("write conn");
            conn.execute("UPDATE character_snapshot_items SET rarity = NULL", [])
                .expect("null snapshot rarity");
            conn.execute(
                "UPDATE game_state_storage SET rarity = NULL WHERE item_name = 'EpicStack'",
                [],
            )
            .expect("null storage rarity");
            conn.execute(
                "UPDATE game_state_storage SET rarity = 'Uncommon' WHERE item_name = 'KeptStack'",
                [],
            )
            .expect("seed kept storage rarity");
        }
        let r =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("re-import");
        assert!(r.was_duplicate);
        let conn = db.get().expect("read conn");
        let rows: Vec<(String, Option<String>)> = conn
            .prepare("SELECT item_name, rarity FROM game_state_storage ORDER BY item_name")
            .expect("stmt")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("collect rows");
        assert_eq!(
            rows,
            vec![
                ("EpicStack".to_string(), Some("Epic".to_string())),
                ("KeptStack".to_string(), Some("Uncommon".to_string())),
            ],
            "reimport refills NULL storage rarity but leaves known values alone"
        );
    }

    #[test]
    fn placeholder_storage_report_is_rejected() {
        // The game's extra-report bug: "???" name or empty name on the
        // Storage twin. Mirrors placeholder_report_is_rejected
        // (character_commands.rs).
        let db = pool();
        let dir = std::env::temp_dir().join(format!(
            "inv_placeholder_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        for (file, name) in [
            ("Test_Dreva_items_q.json", "???"),
            ("Test_Dreva_items_pad.json", "  ???  "),
            ("Test_Dreva_items_empty.json", ""),
        ] {
            let path = dir.join(file);
            std::fs::write(
                &path,
                serde_json::json!({
                    "Character": name,
                    "ServerName": "Dreva",
                    "Timestamp": "2026-10-22T12:00:00Z",
                    "Report": "Storage",
                    "ReportVersion": 1,
                    "Items": []
                })
                .to_string(),
            )
            .expect("write placeholder report");
            match import_inventory_report_internal(&db, path.to_str().expect("path")) {
                Ok(_) => panic!("placeholder must be rejected: {file}"),
                Err(err) => assert!(err.contains("placeholder"), "unexpected error: {err}"),
            }
        }
        let count: i64 = db
            .get_write()
            .expect("write conn")
            .query_row(
                "SELECT COUNT(*) FROM character_item_snapshots WHERE character_name = '???'",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(count, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_rekeys_legacy_planner_rows_when_real_server_is_discovered() {
        let db = pool();
        {
            let conn = db.get_write().expect("write conn");
            conn.execute_batch(
                "INSERT INTO build_presets (character_id, name)
                 VALUES ('TestPlayer@Unknown', 'LegacyBuild');
                 INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint, updated_at)
                 VALUES ('TestPlayer@Unknown', 'Head', 1, '1|H|Epic|', '2026-01-01');",
            )
            .expect("seed fallback planner rows");
        }
        let result = import_inventory_report_internal(&db, FIXTURE).expect("import fixture");
        assert_eq!(result.character_name, "TestPlayer");
        assert_eq!(result.server_name, "Dreva");
        let conn = db.get().expect("read conn");
        let preset_owner: String = conn
            .query_row(
                "SELECT character_id FROM build_presets WHERE name = 'LegacyBuild'",
                [],
                |row| row.get(0),
            )
            .expect("preset owner");
        assert_eq!(preset_owner, "TestPlayer@Dreva");
        let gear_owner: String = conn
            .query_row(
                "SELECT character_id FROM build_remembered_gear WHERE equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .expect("gear owner");
        assert_eq!(gear_owner, "TestPlayer@Dreva");
    }

    #[test]
    fn import_trims_padded_character_and_server_and_reconciles_planner_rows() {
        let db = pool();
        {
            let conn = db.get_write().expect("write conn");
            conn.execute_batch(
                "INSERT INTO build_presets (character_id, name)
                 VALUES ('TestPlayer@Unknown', 'LegacyBuild');
                 INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint, updated_at)
                 VALUES ('TestPlayer@Unknown', 'Head', 1, '1|H|Epic|', '2026-01-01');",
            )
            .expect("seed fallback planner rows");
        }
        let dir = std::env::temp_dir().join(format!(
            "inv_padded_import_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let contents = std::fs::read_to_string(FIXTURE).expect("fixture read");
        let mut value: serde_json::Value = serde_json::from_str(&contents).expect("fixture json");
        value["Character"] = serde_json::json!("  TestPlayer  ");
        value["ServerName"] = serde_json::json!(" Dreva ");
        let path = dir.join("padded_items.json");
        std::fs::write(&path, value.to_string()).expect("write padded report");

        let result =
            import_inventory_report_internal(&db, path.to_str().expect("path")).expect("import");
        assert_eq!(result.character_name, "TestPlayer");
        assert_eq!(result.server_name, "Dreva");

        let conn = db.get().expect("read conn");
        let trimmed_snapshot: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_item_snapshots
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| row.get(0),
            )
            .expect("trimmed snapshot count");
        assert_eq!(trimmed_snapshot, 1);
        let padded_snapshot: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_item_snapshots
                 WHERE character_name <> TRIM(character_name)
                    OR server_name <> TRIM(server_name)",
                [],
                |row| row.get(0),
            )
            .expect("padded snapshot count");
        assert_eq!(padded_snapshot, 0);
        let preset_owner: String = conn
            .query_row(
                "SELECT character_id FROM build_presets WHERE name = 'LegacyBuild'",
                [],
                |row| row.get(0),
            )
            .expect("preset owner");
        assert_eq!(preset_owner, "TestPlayer@Dreva");
        let gear_owner: String = conn
            .query_row(
                "SELECT character_id FROM build_remembered_gear WHERE equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .expect("gear owner");
        assert_eq!(gear_owner, "TestPlayer@Dreva");
        std::fs::remove_dir_all(&dir).ok();
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `inventory` IPC payload shapes derive `specta::Type` so
// `src/types/inventory.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test inventory_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<InventoryImportResult>()
        .register::<InventorySnapshotSummary>()
        .register::<SnapshotItem>()
        .register::<InventorySummary>()
        .register::<CrossCharacterItem>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/inventory.specta.ts` must equal
    /// what `export_bindings` derives from the `inventory` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test inventory_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_inventory_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/inventory.specta.ts",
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
