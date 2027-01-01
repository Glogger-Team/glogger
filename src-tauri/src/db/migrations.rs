use rusqlite::{Connection, Result};

/// Run all database migrations in order.
///
/// Each migration is applied exactly once and tracked in `schema_migrations`.
/// The v1 migration is the baseline schema — all tables as of the initial release.
/// New schema changes MUST be added as new numbered migrations (v2, v3, …) below.
/// Never modify migration_v1 after it has shipped — existing user databases already
/// have that schema applied and won't re-run it.
///
/// Example of adding a new migration:
/// ```text
/// if current_version < 2 {
///     migration_v2_add_foo(conn)?;
///     super::record_migration(conn, 2)?;
/// }
/// ```
pub fn run_migrations(conn: &Connection, tz_offset_seconds: Option<i32>) -> Result<()> {
    // Create migrations table if it doesn't exist
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        )",
        [],
    )?;

    // Identity fingerprints live in their own table so an already-migrated
    // database (v107 without identity) needs no ALTER TABLE. Ownership rule:
    // this CREATE is unconditional and outside the version gate — changing
    // its shape requires a versioned migration with a column guard; editing
    // this literal alone will not upgrade existing databases.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS backfill_file_identity (
            backfill TEXT NOT NULL,
            file_path TEXT NOT NULL,
            identity TEXT,
            PRIMARY KEY (backfill, file_path)
        )",
        [],
    )?;

    let current_version = super::get_schema_version(conn)?;

    // Apply every pending migration inside one transaction so a mid-run
    // failure rolls the whole run back and leaves `schema_migrations` at the
    // last committed version (a non-idempotent ALTER/CREATE mid-way would
    // otherwise leave a half-applied schema). `&tx` coerces to `&Connection`
    // at every `migration_vN(..)` / `record_migration(..)` call site.
    let tx = conn.unchecked_transaction()?;
    let conn = &tx;

    if current_version < 1 {
        migration_v1_unified_schema(conn)?;
        super::record_migration(conn, 1)?;
    }

    if current_version < 2 {
        migration_v2_skill_base_level(conn)?;
        super::record_migration(conn, 2)?;
    }

    if current_version < 3 {
        migration_v3_fix_skill_levels(conn)?;
        super::record_migration(conn, 3)?;
    }

    if current_version < 4 {
        migration_v4_fix_crafting_project_cascade(conn)?;
        super::record_migration(conn, 4)?;
    }

    if current_version < 5 {
        migration_v5_build_planner(conn)?;
        super::record_migration(conn, 5)?;
    }

    if current_version < 6 {
        migration_v6_build_preset_slot_items(conn)?;
        super::record_migration(conn, 6)?;
    }

    if current_version < 7 {
        migration_v7_build_preset_abilities(conn)?;
        super::record_migration(conn, 7)?;
    }

    if current_version < 8 {
        migration_v8_slot_item_level_rarity(conn)?;
        super::record_migration(conn, 8)?;
    }

    if current_version < 9 {
        migration_v9_slot_per_slot_skills(conn)?;
        super::record_migration(conn, 9)?;
    }

    if current_version < 10 {
        migration_v10_crafting_groups_and_stock_targets(conn)?;
        super::record_migration(conn, 10)?;
    }

    if current_version < 11 {
        migration_v11_character_deaths(conn)?;
        super::record_migration(conn, 11)?;
    }

    if current_version < 12 {
        migration_v12_game_state_area(conn)?;
        super::record_migration(conn, 12)?;
    }

    if current_version < 13 {
        migration_v13_death_damage_type(conn)?;
        super::record_migration(conn, 13)?;
    }

    if current_version < 14 {
        migration_v14_death_damage_sources(conn)?;
        super::record_migration(conn, 14)?;
    }

    if current_version < 15 {
        migration_v15_item_transactions(conn)?;
        super::record_migration(conn, 15)?;
    }

    if current_version < 16 {
        migration_v16_survey_data_imports(conn)?;
        super::record_migration(conn, 16)?;
    }

    if current_version < 17 {
        migration_v17_gift_log(conn)?;
        super::record_migration(conn, 17)?;
    }

    if current_version < 18 {
        let applied = migration_v18_fix_timestamps(conn, tz_offset_seconds)?;
        if applied {
            super::record_migration(conn, 18)?;
        }
    }

    if current_version < 19 {
        migration_v19_price_helper(conn)?;
        super::record_migration(conn, 19)?;
    }

    if current_version < 20 {
        migration_v20_project_pricing(conn)?;
        super::record_migration(conn, 20)?;
    }

    if current_version < 21 {
        migration_v21_build_preset_cp_recipes(conn)?;
        super::record_migration(conn, 21)?;
    }

    if current_version < 22 {
        migration_v22_resuscitations(conn)?;
        super::record_migration(conn, 22)?;
    }

    if current_version < 23 {
        migration_v23_stall_events(conn)?;
        super::record_migration(conn, 23)?;
    }

    if current_version < 24 {
        migration_v24_npc_vendor(conn)?;
        super::record_migration(conn, 24)?;
    }

    if current_version < 25 {
        migration_v25_item_transaction_provenance(conn)?;
        super::record_migration(conn, 25)?;
    }

    if current_version < 26 {
        migration_v26_survey_tracker_rewrite(conn)?;
        super::record_migration(conn, 26)?;
    }

    if current_version < 27 {
        migration_v27_drop_legacy_survey_tables(conn)?;
        super::record_migration(conn, 27)?;
    }

    if current_version < 28 {
        migration_v28_backfill_survey_use_areas(conn)?;
        super::record_migration(conn, 28)?;
    }

    if current_version < 29 {
        migration_v29_session_name_and_timestamps(conn)?;
        super::record_migration(conn, 29)?;
    }

    if current_version < 30 {
        migration_v30_normalize_survey_use_areas(conn)?;
        super::record_migration(conn, 30)?;
    }

    if current_version < 31 {
        migration_v31_abilities_internal_name(conn)?;
        super::record_migration(conn, 31)?;
    }

    if current_version < 32 {
        migration_v32_brewing_discoveries(conn)?;
        super::record_migration(conn, 32)?;
    }

    if current_version < 33 {
        migration_v33_new_game_state_tables(conn)?;
        super::record_migration(conn, 33)?;
    }

    if current_version < 34 {
        migration_v34_milking_and_stats(conn)?;
        super::record_migration(conn, 34)?;
    }

    if current_version < 35 {
        migration_v35_attribute_extremes(conn)?;
        super::record_migration(conn, 35)?;
    }

    if current_version < 36 {
        migration_v36_player_milking_log(conn)?;
        super::record_migration(conn, 36)?;
    }

    if current_version < 37 {
        migration_v37_words_of_power(conn)?;
        super::record_migration(conn, 37)?;
    }

    if current_version < 38 {
        migration_v38_self_milking(conn)?;
        super::record_migration(conn, 38)?;
    }

    if current_version < 39 {
        migration_v39_teleportation_binds(conn)?;
        super::record_migration(conn, 39)?;
    }

    if current_version < 40 {
        migration_v40_user_timers(conn)?;
        super::record_migration(conn, 40)?;
    }

    if current_version < 41 {
        migration_v41_garden_almanac(conn)?;
        super::record_migration(conn, 41)?;
    }

    if current_version < 42 {
        migration_v42_player_messages(conn)?;
        super::record_migration(conn, 42)?;
    }

    if current_version < 43 {
        migration_v43_hoplology_studies(conn)?;
        super::record_migration(conn, 43)?;
    }

    if current_version < 44 {
        migration_v44_hoplology_dedup(conn)?;
        super::record_migration(conn, 44)?;
    }

    if current_version < 45 {
        migration_v45_kill_tracking(conn)?;
        super::record_migration(conn, 45)?;
    }

    if current_version < 46 {
        migration_v46_gourmand_manually_marked(conn)?;
        super::record_migration(conn, 46)?;
    }

    if current_version < 47 {
        migration_v47_imported_kill_loot_data(conn)?;
        super::record_migration(conn, 47)?;
    }

    if current_version < 48 {
        migration_v48_kill_dedup_and_ingest_tracking(conn)?;
        super::record_migration(conn, 48)?;
    }

    if current_version < 49 {
        migration_v49_corpse_search_loot_model(conn)?;
        super::record_migration(conn, 49)?;
    }

    if current_version < 50 {
        migration_v50_corpse_extracts(conn)?;
        super::record_migration(conn, 50)?;
    }

    if current_version < 51 {
        migration_v51_combat_wisdom_earns(conn)?;
        super::record_migration(conn, 51)?;
    }

    if current_version < 52 {
        migration_v52_vendor_earnings(conn)?;
        super::record_migration(conn, 52)?;
    }

    if current_version < 53 {
        migration_v53_persist_imported_drop_data(conn)?;
        super::record_migration(conn, 53)?;
    }

    if current_version < 54 {
        migration_v54_zone_aware_drops(conn)?;
        super::record_migration(conn, 54)?;
    }

    if current_version < 55 {
        migration_v55_loadout_aware_drops(conn)?;
        super::record_migration(conn, 55)?;
    }

    if current_version < 56 {
        migration_v56_currency_estimate(conn)?;
        super::record_migration(conn, 56)?;
    }

    if current_version < 57 {
        migration_v57_fix_chat_fts_delete_triggers(conn)?;
        super::record_migration(conn, 57)?;
    }

    if current_version < 58 {
        migration_v58_roulette_results(conn)?;
        super::record_migration(conn, 58)?;
    }

    if current_version < 59 {
        migration_v59_project_entry_slot_pins(conn)?;
        super::record_migration(conn, 59)?;
    }

    if current_version < 60 {
        migration_v60_survey_use_id_index(conn)?;
        super::record_migration(conn, 60)?;
    }

    if current_version < 61 {
        migration_v61_poems(conn)?;
        super::record_migration(conn, 61)?;
    }

    if current_version < 62 {
        migration_v62_purge_misattributed_xogrite(conn)?;
        super::record_migration(conn, 62)?;
    }

    if current_version < 63 {
        migration_v63_milking_timers_per_cow(conn)?;
        super::record_migration(conn, 63)?;
    }

    if current_version < 64 {
        migration_v64_arena_matches(conn)?;
        super::record_migration(conn, 64)?;
    }

    if current_version < 65 {
        migration_v65_arena_bets(conn)?;
        super::record_migration(conn, 65)?;
    }

    if current_version < 66 {
        migration_v66_harvest_almanac(conn)?;
        super::record_migration(conn, 66)?;
    }

    if current_version < 67 {
        migration_v67_food_sources(conn)?;
        super::record_migration(conn, 67)?;
    }

    if current_version < 68 {
        migration_v68_stall_price_observations(conn)?;
        super::record_migration(conn, 68)?;
    }

    if current_version < 69 {
        migration_v69_chat_channel_timestamp_index(conn)?;
        super::record_migration(conn, 69)?;
    }

    if current_version < 70 {
        migration_v70_canonical_food_categories(conn)?;
        super::record_migration(conn, 70)?;
    }

    if current_version < 71 {
        migration_v71_player_pooping_log(conn)?;
        super::record_migration(conn, 71)?;
    }

    if current_version < 72 {
        migration_v72_milking_dedup(conn)?;
        super::record_migration(conn, 72)?;
    }

    if current_version < 73 {
        migration_v73_milking_cooldown_unknown(conn)?;
        super::record_migration(conn, 73)?;
    }

    if current_version < 74 {
        migration_v74_snapshot_skill_abilities(conn)?;
        super::record_migration(conn, 74)?;
    }

    if current_version < 75 {
        migration_v75_achievements(conn)?;
        super::record_migration(conn, 75)?;
    }

    if current_version < 76 {
        migration_v76_npc_favor_details(conn)?;
        super::record_migration(conn, 76)?;
    }

    if current_version < 77 {
        migration_v77_roulette_number_check(conn)?;
        super::record_migration(conn, 77)?;
    }

    if current_version < 78 {
        migration_v78_milking_tz_twins(conn)?;
        super::record_migration(conn, 78)?;
    }

    if current_version < 79 {
        migration_v79_milking_tz_twins_corrected(conn)?;
        super::record_migration(conn, 79)?;
    }

    if current_version < 80 {
        migration_v80_currency_anchor_space_format(conn)?;
        super::record_migration(conn, 80)?;
    }

    if current_version < 81 {
        migration_v81_snapshot_item_details(conn)?;
        super::record_migration(conn, 81)?;
    }

    if current_version < 82 {
        migration_v82_purge_placeholder_characters(conn)?;
        super::record_migration(conn, 82)?;
    }

    if current_version < 83 {
        migration_v83_clear_divergent_ordinal_details(conn)?;
        super::record_migration(conn, 83)?;
    }

    if current_version < 84 {
        migration_v84_stall_inventory_baseline(conn)?;
        super::record_migration(conn, 84)?;
    }

    if current_version < 85 {
        migration_v85_drop_vendor_prices(conn)?;
        super::record_migration(conn, 85)?;
    }

    if current_version < 86 {
        migration_v86_drop_stall_price_observations(conn)?;
        super::record_migration(conn, 86)?;
    }

    if current_version < 87 {
        migration_v87_reclassify_hire_events(conn)?;
        super::record_migration(conn, 87)?;
    }

    if current_version < 88 {
        migration_v88_stamp_hire_owner(conn)?;
        super::record_migration(conn, 88)?;
    }

    if current_version < 89 {
        migration_v89_collapse_stall_reingest_dupes(conn)?;
        super::record_migration(conn, 89)?;
    }

    if current_version < 90 {
        migration_v90_collapse_stall_same_batch_dupes(conn)?;
        super::record_migration(conn, 90)?;
    }

    if current_version < 91 {
        migration_v91_vip_json_logging(conn)?;
        super::record_migration(conn, 91)?;
    }

    if current_version < 92 {
        migration_v92_farming_session_character(conn)?;
        super::record_migration(conn, 92)?;
    }
    if current_version < 93 {
        migration_v93_chat_null_sender_dedup(conn)?;
        super::record_migration(conn, 93)?;
    }
    if current_version < 94 {
        migration_v94_kill_loot_receipt_identity(conn)?;
        super::record_migration(conn, 94)?;
    }

    if current_version < 95 {
        migration_v95_drop_dead_schema(conn)?;
        super::record_migration(conn, 95)?;
    }

    if current_version < 96 {
        migration_v96_item_ledger_source_line(conn)?;
        super::record_migration(conn, 96)?;
    }

    if current_version < 97 {
        migration_v97_favor_source_line(conn)?;
        super::record_migration(conn, 97)?;
    }
    if current_version < 98 {
        migration_v98_timestamp_space_contract(conn)?;
        super::record_migration(conn, 98)?;
    }
    if current_version < 99 {
        migration_v99_drop_kill_loot_link_table(conn)?;
        super::record_migration(conn, 99)?;
    }
    if current_version < 100 {
        migration_v100_drop_player_prev_loot_added(conn)?;
        super::record_migration(conn, 100)?;
    }

    if current_version < 101 {
        migration_v101_xp_award_ledger(conn)?;
        super::record_migration(conn, 101)?;
    }

    if current_version < 102 {
        migration_v102_drop_garden_almanac_history(conn)?;
        super::record_migration(conn, 102)?;
    }

    if current_version < 103 {
        migration_v103_council_event_ledger(conn)?;
        super::record_migration(conn, 103)?;
    }

    if current_version < 104 {
        migration_v104_quest_accept_ledger(conn)?;
        super::record_migration(conn, 104)?;
    }
    if current_version < 105 {
        migration_v105_storage_item_rarity(conn)?;
        super::record_migration(conn, 105)?;
    }

    if current_version < 106 {
        migration_v106_npc_favor_details_replay(conn)?;
        super::record_migration(conn, 106)?;
    }

    if current_version < 107 {
        migration_v107_backfill_cursors(conn)?;
        super::record_migration(conn, 107)?;
    }

    if current_version < 108 {
        migration_v108_remembered_build_gear(conn)?;
        super::record_migration(conn, 108)?;
    }

    if current_version < 109 {
        migration_v109_hidden_recipe_items(conn)?;
        super::record_migration(conn, 109)?;
    }

    if current_version < 110 {
        migration_v110_remembered_gear_fingerprint(conn)?;
        super::record_migration(conn, 110)?;
    }

    if current_version < 111 {
        migration_v111_remembered_gear_cache_reset(conn)?;
        super::record_migration(conn, 111)?;
    }

    if current_version < 112 {
        migration_v112_collapse_orphaned_loot_twins(conn)?;
        super::record_migration(conn, 112)?;
    }

    if current_version < 113 {
        migration_v113_quest_completion_ledger(conn)?;
        super::record_migration(conn, 113)?;
    }

    if current_version < 114 {
        migration_v114_user_timer_client_id(conn)?;
        super::record_migration(conn, 114)?;
    }

    if current_version < 115 {
        migration_v115_currency_quantity_history(conn)?;
        super::record_migration(conn, 115)?;
    }

    if current_version < 116 {
        migration_v116_item_quantity_history(conn)?;
        super::record_migration(conn, 116)?;
    }

    tx.commit()?;
    Ok(())
}

/// Migration V73: let a cow cooldown admit that its milk time is unknown.
///
/// The game's "You've already milked X in the past hour." error only bounds the
/// milk: it happened somewhere in `(T-60m, T]`, so a timer that claims a point
/// either lies optimistically or pessimistically. With `cooldown_unknown = 1`,
/// `last_milked_at` is documented as the *earliest observed failed attempt* —
/// giving a provable upper bound on the remaining cooldown
/// (`≤ attempt + 60m - now`) that the widget renders as "≤ 45m" instead of a
/// fabricated countdown. A successful milk clears the flag and stores the true
/// time. Pre-existing rows default to 0 (they hold the old 59-minute guess,
/// which is indistinguishable from a real stamp — they age out on the next milk).
fn migration_v73_milking_cooldown_unknown(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE milking_timers ADD COLUMN cooldown_unknown INTEGER NOT NULL DEFAULT 0;",
    )?;
    Ok(())
}

/// Migration V74: persist known abilities per skill per character snapshot.
///
/// `SkillData.abilities` was parsed from `/outputcharacter` exports but dropped
/// (never stored). Every `character_snapshots.raw_json` already contains the
/// arrays, so new imports populate this table; old snapshots simply have no
/// rows (no backfill — re-import the export to populate).
fn migration_v74_snapshot_skill_abilities(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE snapshot_skill_abilities (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            skill_name TEXT NOT NULL,
            ability_key TEXT NOT NULL,
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_skill_abilities_snapshot ON snapshot_skill_abilities(snapshot_id);
        CREATE INDEX idx_skill_abilities_ability ON snapshot_skill_abilities(ability_key, snapshot_id);",
    )?;
    Ok(())
}

/// Migration V75: CDN achievement reference table (read-only catalog).
///
/// `achievements.json` is a small array (11 entries at v487) of `{id, name,
/// description, iconType}` keyed by string `id` (e.g. `Combat_Any_25`). No
/// per-character unlock tracking: the game is the tracker, first-round
/// achievements are retroactive on login, and no log signal is known — so a
/// flat catalog is all we persist. Standalone table (no snapshot FK): it is
/// global CDN reference data like `quests`/`areas`, not per-snapshot rows.
fn migration_v75_achievements(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE achievements (
            id TEXT PRIMARY KEY,
            name TEXT,
            description TEXT,
            icon_type TEXT
        );
        CREATE INDEX idx_achievements_name ON achievements(name);",
    )?;
    Ok(())
}

/// Migration V76: new VIP-report NPC columns from the 10/21/2026 update.
///
/// VIP exports gained raw favor points, councils spent at the vendor, vendor
/// reset time, and GUI player notes per NPC. All nullable: older exports omit
/// them, and the importer passes NULLs through (serde `default` on `Option`
/// fields). No backfill — re-import the export to populate.
fn migration_v76_npc_favor_details(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE character_npc_favor ADD COLUMN favor REAL;
         ALTER TABLE character_npc_favor ADD COLUMN councils_spent_at_vendor INTEGER;
         ALTER TABLE character_npc_favor ADD COLUMN vendor_reset_time TEXT;
         ALTER TABLE character_npc_favor ADD COLUMN player_notes TEXT;",
    )?;
    Ok(())
}

/// Migration V77: constrain `roulette_results.number` to the European wheel
/// (0..=36). SQLite cannot add a CHECK to an existing table, so rebuild it
/// (the v38 precedent). Out-of-range rows predate the parser guard and are
/// deleted — they cannot be real spins.
fn migration_v77_roulette_number_check(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM roulette_results WHERE number < 0 OR number > 36;
         CREATE TABLE roulette_results_new (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             spun_at TEXT NOT NULL,
             number INTEGER NOT NULL CHECK (number BETWEEN 0 AND 36)
         );
         INSERT INTO roulette_results_new (id, spun_at, number)
             SELECT id, spun_at, number FROM roulette_results;
         DROP TABLE roulette_results;
         ALTER TABLE roulette_results_new RENAME TO roulette_results;
         CREATE UNIQUE INDEX idx_roulette_dedup
             ON roulette_results(spun_at, number);",
    )?;
    Ok(())
}

/// Migration V78: collapse `player_milking_log` tz twins — SUPERSEDED by V79.
/// Shipped with the twin comparison backwards and matched nothing; harmless
/// no-op kept as a version marker. See V79 for the corrected predicate.
fn migration_v78_milking_tz_twins(_conn: &Connection) -> Result<()> {
    // Superseded by V79: shipped with the twin comparison backwards (matched
    // nothing on affected DBs — harmless no-op). Stays as a version marker so
    // the chain never rewinds.
    Ok(())
}

/// Migration V80: normalize `currency_estimate.anchor_at` to space-format UTC.
///
/// Export stamps are ISO (`2026-10-21T12:00:00Z`); the writer used to strip
/// only the trailing `Z`, leaving `2026-10-21T12:00:00`. Chat event stamps
/// are space-format (`%Y-%m-%d %H:%M:%S`), and at string position 10 a space
/// (0x20) sorts before `T` (0x54) — so same-calendar-day post-export events
/// compared *less* than their own anchor and the `event_ts > anchor_at`
/// accrual guard silently dropped intraday wallet deltas until midnight. The
/// writer now normalizes (`T` → space); this migration repairs existing rows.
/// Next-day events were unaffected (date prefix decides), and the writer-side
/// `WHERE anchor_at IS NULL OR excluded.anchor_at > ...` re-anchor rule
/// compares normalised new values against repaired old ones, so no
/// re-import ordering hazard.
fn migration_v80_currency_anchor_space_format(conn: &Connection) -> Result<()> {
    // Minimal test fixtures (e.g. the roulette v77 test) build only the
    // tables they need — skip when the estimate table is absent (same guard
    // shape as v79).
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'currency_estimate')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok(());
    }
    conn.execute_batch(
        "UPDATE currency_estimate
            SET anchor_at = replace(anchor_at, 'T', ' ')
          WHERE anchor_at LIKE '%T%';",
    )?;
    Ok(())
}

/// Migration V81: persist dropped Storage-export item detail fields.
///
/// The `Export Storage as JSON` report carries `IsAugmented`, `DyeCount`,
/// `Inscription`, and `Inscriber` per item, but the importer dropped them
/// (never stored). All nullable: most items omit them, and the importer
/// passes NULLs through (serde `default` on `Option` fields).
/// Backfill: already-imported snapshots keep their `raw_json`, and the
/// duplicate-import path skips re-insert, so this migration replays each
/// stored report's `Items` array into the four columns (fill-only: only
/// NULL columns are touched, and serde defaults keep absent keys NULL).
/// `IngredientItemTypeIds` gets no column: brewing already reads it off
/// `raw_json`.
fn migration_v81_snapshot_item_details(conn: &Connection) -> Result<()> {
    // Minimal test fixtures build only the tables they need — skip when
    // the snapshot-items table is absent (same guard shape as v79/v80).
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshot_items')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok(());
    }
    conn.execute_batch(
        "ALTER TABLE character_snapshot_items ADD COLUMN is_augmented INTEGER;
         ALTER TABLE character_snapshot_items ADD COLUMN dye_count INTEGER;
         ALTER TABLE character_snapshot_items ADD COLUMN inscription TEXT;
         ALTER TABLE character_snapshot_items ADD COLUMN inscriber TEXT;",
    )?;
    // Backfill existing rows from each stored report. A malformed JSON entry
    // or missing key skips that item's update, never the migration; SQLite
    // execution failures propagate so the run retries instead of recording
    // v81 with rows left unprocessed.
    let snapshots: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, raw_json FROM character_item_snapshots WHERE raw_json IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (snapshot_id, raw_json) in snapshots {
        let parsed: serde_json::Value = match serde_json::from_str(&raw_json) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let items = match parsed.get("Items").and_then(|v| v.as_array()) {
            Some(items) => items,
            None => continue,
        };
        // Same ordinal matching as the duplicate-import path: (type_id,
        // vault) repeats within a report, so the Nth entry targets the Nth
        // stored row ordered by id.
        let mut ordinals: std::collections::HashMap<(i64, String), i64> =
            std::collections::HashMap::new();
        for item in items {
            let type_id = item.get("TypeID").and_then(|v| v.as_i64());
            let vault = item
                .get("StorageVault")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let type_id = match type_id {
                Some(id) => id,
                None => continue,
            };
            // Increment for EVERY entry (even all-NULL ones) so ordinals agree
            // entry-for-entry with the duplicate-import path, which executes
            // (harmless no-op) UPDATEs for valueless entries too.
            let key = (type_id, vault.to_string());
            let ordinal = ordinals.entry(key).or_insert(0);
            let offset = *ordinal;
            *ordinal += 1;
            let is_augmented = item.get("IsAugmented").and_then(|v| v.as_bool());
            let dye_count = item.get("DyeCount").and_then(|v| v.as_i64());
            let inscription = item.get("Inscription").and_then(|v| v.as_str());
            let inscriber = item.get("Inscriber").and_then(|v| v.as_str());
            if is_augmented.is_none()
                && dye_count.is_none()
                && inscription.is_none()
                && inscriber.is_none()
            {
                continue;
            }
            conn.execute(
                "UPDATE character_snapshot_items
                 SET is_augmented = COALESCE(is_augmented, ?1),
                     dye_count = COALESCE(dye_count, ?2),
                     inscription = COALESCE(inscription, ?3),
                     inscriber = COALESCE(inscriber, ?4)
                 WHERE id = (
                     SELECT id FROM character_snapshot_items
                     WHERE item_snapshot_id = ?5 AND type_id = ?6 AND storage_vault = ?7
                     ORDER BY id LIMIT 1 OFFSET ?8
                 )",
                rusqlite::params![
                    is_augmented,
                    dye_count,
                    inscription,
                    inscriber,
                    snapshot_id,
                    type_id,
                    vault,
                    offset
                ],
            )?;
        }
    }
    Ok(())
}

/// Migration V82: purge `???` placeholder character rows.
///
/// The game occasionally emits a placeholder extra report
/// (`Character_???.json`, race `error`); its Storage twin imported
/// unguarded into `game_state_inventory` / `game_state_storage` /
/// `character_item_snapshots` under `character_name = '???'`. The import
/// paths now reject the placeholder, and the aggregate reads filter it —
/// this is the one-time repair for rows already stored. `???` can never be
/// a legitimate name, so the predicate (`TRIM(character_name) IN ('', '???')`)
/// matches the Rust `is_placeholder_report` name half. `TRIM(NULL)` is NULL
/// (never matches), so the nullable `character` columns on `enemy_kills` /
/// `corpse_extracts` are untouched by the sweep. Idempotent: a no-op once clean.
fn migration_v82_purge_placeholder_characters(conn: &Connection) -> Result<()> {
    // Table list mirrors delete_character (setup_commands.rs): every
    // (character_name, server_name) table gets the placeholder predicate.
    const GAME_STATE_TABLES: &[&str] = &[
        "game_state_active_skills",
        "game_state_area",
        "game_state_attributes",
        "game_state_books",
        "game_state_combat",
        "game_state_currencies",
        "game_state_directed_goals",
        "game_state_effects",
        "game_state_equipment",
        "game_state_favor",
        "game_state_gift_log",
        "game_state_guild",
        "game_state_inventory",
        "game_state_mount",
        "game_state_npc_vendor",
        "game_state_recipes",
        "game_state_session",
        "game_state_skills",
        "game_state_storage",
        "game_state_strings",
        "game_state_teleportation",
    ];
    const SCOPED_TABLES: &[&str] = &[
        "open_multihit_nodes",
        "character_deaths",
        "character_report_stats",
        "character_resuscitations",
        "corpse_extracts",
        "currency_estimate",
        "enemy_kills",
        "garden_almanac",
        "garden_almanac_history",
        "harvest_almanac",
        "hoplology_studies",
        "item_transactions",
        "milking_timers",
        "player_messages",
        "player_milking_log",
        "player_pooping_log",
        "stall_price_observations",
        "survey_uses",
        "survey_sessions",
        "tracked_skills",
        "user_timers",
        "words_of_power",
    ];

    // Minimal test fixtures build only the tables they need — every DELETE
    // is guarded by a sqlite_master EXISTS check (same shape as v79/v80/v81),
    // so an absent table skips instead of failing the whole migration run.
    let table_exists = |name: &str| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [name],
            |r| r.get(0),
        )
        .unwrap_or(false)
    };

    for table in GAME_STATE_TABLES.iter().chain(SCOPED_TABLES.iter()) {
        if !table_exists(table) {
            continue;
        }
        conn.execute(
            &format!("DELETE FROM {table} WHERE TRIM(character_name) IN ('', '???')"),
            [],
        )?;
    }

    // Child rows via their resolved parent ids (snapshot children first, then
    // the snapshot parents). `character_item_snapshots` is intentionally
    // absent from SCOPED_TABLES above: the dedicated block below must resolve
    // its ids first to delete the `character_snapshot_items` children — a
    // scoped pass would remove the parents before their ids are known,
    // orphaning the children where FKs are off. `character_snapshot_items`
    // keys on `item_snapshot_id` (v1 schema `migrations.rs`); the
    // delete_character.rs plural variant is an unrelated table. CASCADE
    // covers these on the pool, but explicit deletes keep the sweep working
    // where FKs are off.
    if table_exists("character_snapshots") {
        let has_child = |name: &str| table_exists(name);
        let snapshot_ids: Vec<i64> = {
            let mut stmt = conn.prepare(
                "SELECT id FROM character_snapshots WHERE TRIM(character_name) IN ('', '???')",
            )?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for child in [
            "character_skill_levels",
            "character_npc_favor",
            "character_recipe_completions",
            "character_stats",
            "character_currencies",
            "character_active_quests",
            "snapshot_skill_abilities",
        ] {
            if !has_child(child) {
                continue;
            }
            for sid in &snapshot_ids {
                conn.execute(
                    &format!("DELETE FROM {child} WHERE snapshot_id = ?1"),
                    rusqlite::params![sid],
                )?;
            }
        }
        conn.execute(
            "DELETE FROM character_snapshots WHERE TRIM(character_name) IN ('', '???')",
            [],
        )?;
    }

    if table_exists("character_item_snapshots") {
        if table_exists("character_snapshot_items") {
            let item_snapshot_ids: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM character_item_snapshots WHERE TRIM(character_name) IN ('', '???')",
                )?;
                let rows = stmt.query_map([], |row| row.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for sid in &item_snapshot_ids {
                conn.execute(
                    "DELETE FROM character_snapshot_items WHERE item_snapshot_id = ?1",
                    rusqlite::params![sid],
                )?;
            }
        }
        // The parent rows live only here now (not in SCOPED_TABLES, so the
        // ids above resolve before the parents are removed).
        conn.execute(
            "DELETE FROM character_item_snapshots WHERE TRIM(character_name) IN ('', '???')",
            [],
        )?;
    }

    // `???` is never a legitimate registered name; remove it outright
    // (no server scope to preserve here — the placeholder is global).
    if table_exists("user_characters") {
        conn.execute(
            "DELETE FROM user_characters WHERE TRIM(character_name) IN ('', '???')",
            [],
        )?;
    }
    Ok(())
}

/// Migration V83: clear possibly-mistagged ordinal backfill details.
///
/// V81 backfilled `is_augmented`/`dye_count`/`inscription`/`inscriber` by
/// matching the Nth file entry to the Nth stored row (`ORDER BY id`) per
/// (type_id, vault) group. When a group's stored count diverges from the
/// file count (rows deleted/re-inserted out of order), blind ordinal writes
/// silently mistag twin stacks. V81 shipped in v1.9.1 without a guard and
/// must not be edited — this is the one-time repair: for each snapshot,
/// compare per-group file counts (from stored `raw_json`) against stored
/// row counts, and NULL out the four detail columns for divergent groups.
/// Clearing is safer than keeping possibly-wrong values; the live
/// duplicate-import path (now guarded) re-backfills correctly on the next
/// re-import. Idempotent: a no-op once clean.
fn migration_v83_clear_divergent_ordinal_details(conn: &Connection) -> Result<()> {
    // Minimal test fixtures build only the tables they need — absent tables
    // skip instead of failing the whole migration run (same shape as v82).
    let table_exists = |name: &str| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [name],
            |r| r.get(0),
        )
        .unwrap_or(false)
    };
    if !table_exists("character_item_snapshots") || !table_exists("character_snapshot_items") {
        return Ok(());
    }
    let snapshots: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, raw_json FROM character_item_snapshots WHERE raw_json IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (snapshot_id, raw_json) in snapshots {
        let parsed: serde_json::Value = match serde_json::from_str(&raw_json) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let items = match parsed.get("Items").and_then(|v| v.as_array()) {
            Some(items) => items,
            None => continue,
        };
        let mut file_counts: std::collections::HashMap<(i64, String), i64> =
            std::collections::HashMap::new();
        for item in items {
            let type_id = item.get("TypeID").and_then(|v| v.as_i64());
            let vault = item
                .get("StorageVault")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(id) = type_id {
                *file_counts.entry((id, vault)).or_insert(0) += 1;
            }
        }
        let stored: std::collections::HashMap<(i64, String), i64> = {
            let mut stmt = conn.prepare(
                "SELECT type_id, storage_vault, COUNT(*) FROM character_snapshot_items
                 WHERE item_snapshot_id = ?1 GROUP BY type_id, storage_vault",
            )?;
            let rows = stmt.query_map([snapshot_id], |r| {
                Ok((
                    (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                    r.get::<_, i64>(2)?,
                ))
            })?;
            rows.collect::<Result<_, _>>()?
        };
        for ((type_id, vault), n) in &file_counts {
            let s = stored.get(&(*type_id, vault.clone())).copied().unwrap_or(0);
            if s != *n {
                eprintln!(
                    "[migration_v83] clearing possibly-mistagged details for ({type_id}, {vault}): file={n} stored={s}"
                );
                conn.execute(
                    "UPDATE character_snapshot_items
                     SET is_augmented = NULL, dye_count = NULL,
                         inscription = NULL, inscriber = NULL
                     WHERE item_snapshot_id = ?1 AND type_id = ?2 AND storage_vault = ?3",
                    rusqlite::params![snapshot_id, type_id, vault],
                )?;
            }
        }
    }
    Ok(())
}

/// Migration V84: Stall Tracker opening-stock baseline — a manual ground truth
/// for inventory the shop-log history no longer covers (scrolled-out
/// `added`/`visible` events, or `ProcessBook` dark periods).
///
/// One row per (owner, item): the user counts their stall stock in-game and
/// records qty + price. `get_stall_inventory` seeds the tier replay from these
/// rows (priced tiers, dated at the baseline's `recorded_at`), then replays
/// shop-log events after that timestamp on top. Updating a baseline is an
/// upsert on the UNIQUE key; clearing the pane is a DELETE per owner.
fn migration_v84_stall_inventory_baseline(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE stall_inventory_baseline (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner TEXT NOT NULL,
            item TEXT NOT NULL,
            quantity INTEGER NOT NULL,
            price_unit REAL,
            recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%S', 'now', 'localtime')),
            note TEXT,
            UNIQUE(owner, item)
        );
        CREATE INDEX IF NOT EXISTS idx_stall_baseline_owner
            ON stall_inventory_baseline(owner);",
    )?;
    Ok(())
}

/// Migration V85: drop the dead `vendor_prices` table (decision 2026-11-03).
///
/// Created in the v1 baseline as a CDN vendor-price cache, but nothing ever
/// wrote to it (no writer, no seed, no backfill — sole repo hit is the
/// CREATE TABLE) and nothing ever read from it. The live vendor path prices
/// from the in-memory `vendor_items_by_npc` index (`sources_items.json`
/// Vendor/Barter entries, `value x 1.5`) instead, so the table was
/// unreachable ballast. Archived plans/docs that cited it as a live table
/// are corrected in the same change.
fn migration_v85_drop_vendor_prices(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TABLE IF EXISTS vendor_prices;
         DROP INDEX IF EXISTS idx_vendor_prices_item;
         DROP INDEX IF EXISTS idx_vendor_prices_npc;",
    )?;
    Ok(())
}

/// Migration V86: drop the dead `stall_price_observations` table (decision 2026-11-04).
///
/// Created in v68 for the OCR stall-price capture surface, stripped from the
/// live app in batch-1 (2026-10-30: capture panel, OCR stack, purchase
/// sentinels, all commands gone). No writer or reader has remained since —
/// the table and its rows were unreachable ballast, retained only pending
/// this decision. Re-introduction needs the capture path rebuilt, not these
/// rows. Also removed from `admin_commands::PURGE_TABLES`.
fn migration_v86_drop_stall_price_observations(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TABLE IF EXISTS stall_price_observations;
         DROP INDEX IF EXISTS idx_spo_item;
         DROP INDEX IF EXISTS idx_spo_observed;
         DROP INDEX IF EXISTS idx_spo_stall;",
    )?;
    Ok(())
}
/// Migration V87: reclassify legacy hire rows stored as `unknown`.
///
/// Hire lines (`<player> paid <N> Councils to hire a stall for <H> hours`)
/// parsed as `unknown` before the `hired` action existed
/// (`shop_log_parser.rs::HIRED_RE`): `player` stayed empty and `price_total`
/// NULL. The `stall_events` UNIQUE key excludes `action` and inserts are
/// `OR IGNORE`, so rescan never updates those rows — they stay invisible to
/// the `hired` filter with a blank player and no fee. Match `raw_message`
/// against the hire shape and backfill `action` + `player` + `price_total`,
/// preserving every other column. Idempotent: the `action = 'unknown'`
/// predicate skips already-migrated rows.
fn migration_v87_reclassify_hire_events(conn: &Connection) -> Result<()> {
    // Minimal fixtures (e.g. the roulette v77 test) seed a late
    // `schema_migrations` version without the early tables — skip instead
    // of failing (same shape as v82/v83). Real DBs always carry
    // `stall_events` (created in v23, long before v87 can run).
    let table_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'stall_events')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !table_exists {
        return Ok(());
    }
    conn.execute(
        "UPDATE stall_events
            SET action = 'hired',
                player = substr(raw_message, 1, instr(raw_message, ' paid ') - 1),
                price_total = CAST(substr(raw_message, instr(raw_message, ' paid ') + 6) AS INTEGER)
         WHERE action = 'unknown'
           AND raw_message LIKE '% paid % Councils to hire a stall for %'",
        [],
    )?;
    Ok(())
}

/// Migration V88: stamp the owner on legacy hire rows that lack one.
///
/// Hire lines (`<player> paid <N> Councils to hire a stall for <H> hours`)
/// are owner-only by game mechanics — you can only hire your own stall —
/// and the parser already derives the book-level owner hint from them
/// (`shop_log_parser.rs`: `hired` sits in the owner-action hint set). But
/// v87 only repaired `action`/`player`/`price_total`, and legacy hire rows
/// can carry a missing (`NULL`) or mismatched owner: pre-owner books fell
/// back to the active character at import, which may not have been the
/// shopkeeper. Such rows hide under the wrong label (or none) in every
/// owner-scoped query (`build_filter_where` requires a non-empty owner).
/// Copy `player` into the wrong `owner`; `IS NOT` treats NULL as
/// mismatched, so re-runs converge and then touch zero rows. The
/// `player != ''` guard leaves degenerate rows untouched.
fn migration_v88_stamp_hire_owner(conn: &Connection) -> Result<()> {
    // Same minimal-fixture guard as v87 (roulette v77 synthetic DB has
    // no `stall_events`): skip instead of failing. Real DBs always carry
    // it (created in v23, long before v88 can run).
    let table_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'stall_events')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !table_exists {
        return Ok(());
    }
    conn.execute(
        "UPDATE stall_events
            SET owner = player
         WHERE action = 'hired'
           AND owner IS NOT player
           AND player != ''",
        [],
    )?;
    Ok(())
}

/// Migration V89: collapse same-line `stall_events` duplicates from
/// overlapping-book re-ingests.
///
/// The v23 UNIQUE key compares `(event_timestamp, raw_message, entry_index)`,
/// but `entry_index` is the line's position inside its own book (oldest =
/// 0): the same line parses to a different index in books of different
/// lengths, so every overlapping re-ingest inserted a second row and
/// multiplied `added` quantities (live 2026-11 case: 110 phantom in-stock
/// rows from 3,589 events, 1,818 of them same-line duplicates). The insert
/// path now applies the fullest-witness rule; this migration applies the
/// same rule to rows already stored: per `(event_timestamp, raw_message)`
/// group, the fullest batch (batch = `log_title`/`log_timestamp`, most rows;
/// ties go to the newest batch by MAX(id)) is the witness — its rows stay,
/// every other batch's rows for that line go. A partial-overlap batch
/// carrying fewer copies than an earlier batch held never deletes the
/// surplus real events; each group keeps exactly its fullest batch's rows.
/// Re-runs converge (every group holds one batch) and then delete zero rows.
/// A TEMP TABLE keeps the steps auditable; it vanishes with the connection
/// (migrations run on a single checkout).
fn migration_v89_collapse_stall_reingest_dupes(conn: &Connection) -> Result<()> {
    // Same minimal-fixture guard as v87/v88 (roulette v77 synthetic DB has
    // no `stall_events`): skip instead of failing. Real DBs always carry
    // it (created in v23, long before v89 can run).
    let table_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'stall_events')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !table_exists {
        return Ok(());
    }
    // Legacy imports all stamped the same constant batch (`Imported` /
    // `imported`), so two overlapping legacy files hold the same line as
    // same-batch duplicates at different `entry_index` — the witness GROUP
    // BY above keeps them as if genuine repeats. Collapse those for the
    // inventory-ledger actions (`added`/`visible`/`configured`/`removed`,
    // where dupes replay as phantom stock — the measured 110-row bug):
    // same (timestamp, message) + same legacy batch + different index +
    // 2+ ingest calls (`created_at`) keeps the fullest call's count
    // (`keep_n = MAX(per_call)`, newest ids first — same keeper as v90; a
    // shifted latest call can under-insert, so latest-call-wholesale would
    // delete real repeats a fuller earlier call holds). Mutes NOT carried —
    // collapsed mutes return to visible.
    // Money/display records (`bought`/`collected`/`hired`) and `unknown`
    conn.execute_batch(
        "CREATE TEMPORARY TABLE stall_v89_witness AS
         SELECT own, event_timestamp, raw_message, log_title, log_timestamp FROM (
           SELECT COALESCE(owner, '') AS own, event_timestamp, raw_message, log_title, log_timestamp,
             ROW_NUMBER() OVER (
               PARTITION BY COALESCE(owner, ''), event_timestamp, raw_message
               ORDER BY COUNT(*) DESC, MAX(id) DESC
             ) AS rn
           FROM stall_events
           GROUP BY COALESCE(owner, ''), event_timestamp, raw_message, log_title, log_timestamp
         ) WHERE rn = 1;
         -- Mute carry (same OR-shape as the legacy pass below and the live
         -- insert path): a witness row whose group lost a muted row inherits
         -- the mute, so a muted event never re-enters Sales/Revenue after the
         -- cross-batch DELETE. Per-group OR errs toward muted; the user can
         -- re-unmute the single survivor, while a dropped mute resurrects a
         -- deliberately hidden event with no report. Runs BEFORE the DELETE
         -- (and before the witness table drops) so both sides still exist.
         UPDATE stall_events SET ignored = 1
         WHERE ignored = 0
           AND (COALESCE(owner, ''), event_timestamp, raw_message, log_title, log_timestamp)
               IN (SELECT own, event_timestamp, raw_message, log_title, log_timestamp
                   FROM stall_v89_witness)
           AND EXISTS (
             SELECT 1 FROM stall_events d
             WHERE COALESCE(d.owner, '') = COALESCE(stall_events.owner, '')
               AND d.event_timestamp = stall_events.event_timestamp
               AND d.raw_message = stall_events.raw_message
               AND NOT (d.log_title = stall_events.log_title AND d.log_timestamp = stall_events.log_timestamp)
               AND d.ignored = 1);
         DELETE FROM stall_events
         WHERE (COALESCE(owner, ''), event_timestamp, raw_message, log_title, log_timestamp)
           NOT IN (SELECT own, event_timestamp, raw_message, log_title, log_timestamp
                   FROM stall_v89_witness);
         DROP TABLE stall_v89_witness;
        CREATE TEMPORARY TABLE stall_v89_calls AS
         SELECT COALESCE(owner, '') AS own, event_timestamp, raw_message,
                created_at, COUNT(*) AS per_call,
                COUNT(DISTINCT entry_index) AS per_call_idx
         FROM stall_events
         WHERE log_title = 'Imported' AND log_timestamp = 'imported'
           AND action IN ('added', 'visible', 'configured', 'removed')
         GROUP BY COALESCE(owner, ''), event_timestamp, raw_message, created_at;
        CREATE TEMPORARY TABLE stall_v89_legacy AS
         SELECT own, event_timestamp, raw_message, MAX(per_call) AS keep_n
         FROM stall_v89_calls
         GROUP BY own, event_timestamp, raw_message
         HAVING COUNT(*) > 1
            AND MAX(per_call) > 1
            AND SUM(per_call_idx) > 1;
        DELETE FROM stall_events
         WHERE log_title = 'Imported' AND log_timestamp = 'imported'
           AND action IN ('added', 'visible', 'configured', 'removed')
           AND EXISTS (
             SELECT 1 FROM stall_v89_legacy g
             WHERE g.own = COALESCE(stall_events.owner, '')
               AND g.event_timestamp = stall_events.event_timestamp
               AND g.raw_message = stall_events.raw_message
               AND (SELECT COUNT(*) FROM stall_events k
                    WHERE COALESCE(k.owner, '') = g.own
                      AND k.event_timestamp = g.event_timestamp
                      AND k.raw_message = g.raw_message
                      AND k.id >= stall_events.id) > g.keep_n);
        DROP TABLE stall_v89_legacy;
        DROP TABLE stall_v89_calls;",
    )?;
    Ok(())
}

/// Migration V90: collapse same-batch `stall_events` duplicates the v89
/// legacy pass cannot see (F1 follow-up). The live witness path used to
/// exclude the incoming batch's own rows from its DELETE, so a same-batch
/// re-ingest (watcher re-process of one file at shifted `entry_index` after
/// the sliding window dropped the oldest entry) re-added every line at its
/// new index instead of replacing. The live path now replaces outright;
/// this migration converges rows already stored that way. Same ledger-only
/// scoping as v89 (`added`/`visible`/`configured`/`removed` — NEVER
/// `bought`/`collected`/`hired`/`unknown`, whose identical same-minute
/// multiplicity is real revenue), owner-scoped via `COALESCE(owner, '')`.
/// Shifted re-ingest rows come from SEPARATE ingest calls, genuine repeats
/// from ONE call, so the collapse fires only when a group spans 2+
/// `created_at` values — and keeps a row count equal to the LARGEST
/// per-call count for the group, newest ids first: the old path used
/// `INSERT OR IGNORE`, so a shifted latest call can collide with an old
/// index and insert FEWER rows than the line truly holds (14/15 then 13/14
/// keeps 13 + the newest old row, never 13 alone). Same-call groups (one
/// `created_at`, e.g. 4x contiguous removes in one file) are left alone.
/// Mute flags are NOT carried: the feature is days old, any mute caught in
/// a collapsed group goes back to visible and the user re-mutes. Residual:
/// one call straddling a second boundary would misfire — 0 of 52 live
/// groups observed; `created_at` is one INSERT batch per ingest call on
/// every path. Idempotent: a no-op once each (owner, line) holds one
/// `created_at`.
fn migration_v90_collapse_stall_same_batch_dupes(conn: &Connection) -> Result<()> {
    // Same minimal-fixture guard as v87/v88/v89: skip instead of failing.
    let table_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'stall_events')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !table_exists {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TEMPORARY TABLE stall_v90_calls AS
         SELECT COALESCE(owner, '') AS own, event_timestamp, raw_message,
                created_at, COUNT(*) AS per_call,
                COUNT(DISTINCT entry_index) AS per_call_idx
         FROM stall_events
         WHERE NOT (log_title = 'Imported' AND log_timestamp = 'imported')
           AND action IN ('added', 'visible', 'configured', 'removed')
         GROUP BY COALESCE(owner, ''), event_timestamp, raw_message, created_at;
         CREATE TEMPORARY TABLE stall_v90_samebatch AS
         SELECT own, event_timestamp, raw_message, MAX(per_call) AS keep_n
         FROM stall_v90_calls
         GROUP BY own, event_timestamp, raw_message
         HAVING COUNT(*) > 1
            AND MAX(per_call) > 1
            AND SUM(per_call_idx) > 1;
         DELETE FROM stall_events
         WHERE NOT (log_title = 'Imported' AND log_timestamp = 'imported')
           AND action IN ('added', 'visible', 'configured', 'removed')
           AND EXISTS (
             SELECT 1 FROM stall_v90_samebatch g
             WHERE g.own = COALESCE(stall_events.owner, '')
               AND g.event_timestamp = stall_events.event_timestamp
               AND g.raw_message = stall_events.raw_message
               AND (SELECT COUNT(*) FROM stall_events k
                    WHERE COALESCE(k.owner, '') = g.own
                      AND k.event_timestamp = g.event_timestamp
                      AND k.raw_message = g.raw_message
                      AND k.id >= stall_events.id) > g.keep_n);
         DROP TABLE stall_v90_samebatch;
         DROP TABLE stall_v90_calls;",
    )?;
    Ok(())
}

/// Migration V91: VIP JSON logging schema (single migration for the batch).
///
/// One migration for the whole 2026-11-17 intake batch, which merges as one
/// release: looted-from entity columns (`AddItem` twins), the weekly-gift
/// counter (report snapshots), and the favor event log (`DeltaFavor`
/// lines). An earlier draft split this into V91–V94 with a
/// `json_favor_processed` marker in between — but that marker never shipped:
/// it stored every processed line, i.e. it already was the event log, so
/// the events shape won outright and the intermediate versions were
/// squashed before merge instead of preserved as dead history. No shipped
/// database ever carried versions 92–94.
///
/// VIP JSON `AddItem` lines carry `FromName`/`FromEntityId` (the corpse or
/// entity looted); the English `[Status]` twin has no such data. Both orders
/// converge on one row (see `insert_json_receipt_guarded`), stamped here.
/// Nullable — pre-patch rows and non-loot gains stay NULL. Survey columns
/// (`source_kind`/`source_details`) are untouched: entity is identity-adjacent
/// enrichment, not attribution, so live survey tagging and the scan
/// retro-claim keep working on the same row.
///
/// VIP character-report exports carry `GiftsThisWeek` per NPC (observed:
/// `NPC_Elune → 1`, `NPC_Sulafa → 5`); older exports omit it, so the serde
/// field defaults and the column stays NULL.
///
/// `favor_events` is the per-line log every `DeltaFavor` application writes
/// (`INSERT OR IGNORE` on the full key — rescans collapse, no marker table).
/// Session sums and gift detection derive from it by query. The
/// `game_state_favor.cumulative_delta` integral retires with it — rows are
/// zeroed below (main-line databases may carry stale accruals from the old
/// arm; the label they fed is now computed at read time). Report `favor`
/// absolutes (snapshot path) and the Statehelm weekly counts are untouched.
/// Fill-only backfill for `character_npc_favor.gifts_this_week` (V91).
/// Reports imported before V91 stored `GiftsThisWeek` in
/// `character_snapshots.raw_json`, but the column did not exist — and
/// duplicate re-imports return early, so those cells would stay NULL
/// forever. Parses each affected snapshot once and fills NULL cells from
/// its own JSON. Fixtures without the snapshots table, malformed JSON, or
/// absent keys are skipped, never failed; non-NULL cells are never
/// overwritten (same shape as V81's detail backfill).
fn backfill_gifts_this_week(conn: &Connection) -> Result<()> {
    let has_snapshots: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshots')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
    if has_snapshots {
        let pending: Vec<(i64, String)> = {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT cs.id, cs.raw_json FROM character_snapshots cs
                     JOIN character_npc_favor cnf ON cnf.snapshot_id = cs.id
                     WHERE cnf.gifts_this_week IS NULL AND cs.raw_json IS NOT NULL",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (snapshot_id, raw_json) in pending {
            let parsed: serde_json::Value = match serde_json::from_str(&raw_json) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let npcs = match parsed.get("NPCs").and_then(|v| v.as_object()) {
                Some(npcs) => npcs,
                None => continue,
            };
            for (npc_key, npc) in npcs {
                let gifts = match npc.get("GiftsThisWeek").and_then(|v| v.as_i64()) {
                    Some(g) => g,
                    None => continue,
                };
                conn.execute(
                    "UPDATE character_npc_favor SET gifts_this_week = ?1
                         WHERE snapshot_id = ?2 AND npc_key = ?3 AND gifts_this_week IS NULL",
                    rusqlite::params![gifts, snapshot_id, npc_key],
                )?;
            }
        }
    }
    Ok(())
}

fn migration_v91_vip_json_logging(conn: &Connection) -> Result<()> {
    // Minimal test fixtures build only the tables they need — skip each arm
    // when its table is absent (same shape as V79's milking-log guard).
    let has_ledger: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'item_transactions')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_ledger {
        conn.execute(
            "ALTER TABLE item_transactions ADD COLUMN from_name TEXT",
            [],
        )?;
        conn.execute(
            "ALTER TABLE item_transactions ADD COLUMN from_entity_id INTEGER",
            [],
        )?;
    }
    let has_npc_favor: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_npc_favor')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_npc_favor {
        conn.execute(
            "ALTER TABLE character_npc_favor ADD COLUMN gifts_this_week INTEGER",
            [],
        )?;
        backfill_gifts_this_week(conn)?;
    }
    conn.execute(
        "CREATE TABLE IF NOT EXISTS favor_events (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            npc_key TEXT NOT NULL,
            timestamp TEXT NOT NULL,
            delta REAL NOT NULL,
            PRIMARY KEY (character_name, server_name, npc_key, timestamp, delta)
        )",
        [],
    )?;
    let has_favor: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'game_state_favor')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_favor {
        conn.execute("UPDATE game_state_favor SET cumulative_delta = 0", [])?;
    }
    Ok(())
}

/// Migration V92: attribute farming sessions to a character.
///
/// `farming_sessions` (and its `farming_session_*` child tables, keyed by
/// `session_id` only) predates per-character scoping, so the historic combat
/// baseline aggregates every character's rows. The new columns are NULL by
/// default: legacy rows stay unattributed and the read predicate matches
/// `requested character OR NULL`, so old totals remain visible to every
/// character until new saves attribute going forward. Guarded by table
/// existence like V91 — minimal test fixtures build only what they need.
fn migration_v92_farming_session_character(conn: &Connection) -> Result<()> {
    let has_sessions: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'farming_sessions')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_sessions {
        conn.execute(
            "ALTER TABLE farming_sessions ADD COLUMN character_name TEXT",
            [],
        )?;
        conn.execute(
            "ALTER TABLE farming_sessions ADD COLUMN server_name TEXT",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_farming_sessions_character ON farming_sessions(character_name, server_name)",
            [],
        )?;
    }
    Ok(())
}
/// Migration V93: make the chat dedup key NULL-proof + collapse rescan dupes.
///
/// The UNIQUE key on `(timestamp, channel, sender, message)` never fires for
/// sender-less lines (every `[JSON:*]` event, `[Status]` line, and sender-less
/// system line): SQLite treats NULL as distinct from everything, so
/// `INSERT OR IGNORE` re-inserted them on every file rescan (live 2026-11
/// case: 6,120 excess rows in 3,165 groups, worst a 35x `JSON:EarnedXP` twin;
/// zero dupes among sender-bearing lines). `channel` is nullable too
/// (non-channeled system lines store NULL/NULL), so both columns get the
/// `COALESCE(..., '')` coat or area-transition lines would reduplicate.
/// Collapse keeps the lowest id per group (GROUP BY already unites NULLs);
/// the expression index makes future rescans idempotent. Scoped to
/// `sender IS NULL` — non-null rows cannot duplicate under the old key,
/// so they are never touched.
fn migration_v93_chat_null_sender_dedup(conn: &Connection) -> Result<()> {
    // Minimal-fixture guard (same as v87-v92): skip when chat_messages absent.
    let table_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'chat_messages')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !table_exists {
        return Ok(());
    }
    conn.execute_batch(
        "DELETE FROM chat_messages
          WHERE sender IS NULL
            AND id NOT IN (
                  SELECT MIN(id) FROM chat_messages
                   WHERE sender IS NULL
                   GROUP BY timestamp, channel, message
            );
         DROP INDEX IF EXISTS idx_chat_messages_unique;
         CREATE UNIQUE INDEX idx_chat_messages_unique
             ON chat_messages(timestamp, COALESCE(channel, ''), COALESCE(sender, ''), message);",
    )?;
    Ok(())
}

/// Migration V94: key `enemy_kill_loot` rows by receipt identity.
///
/// Both link paths (`link_kill_loot`, `link_kill_loot_for_kill`) deduped on
/// `(kill_id, item_name, quantity)`, so two same-item receipts from one kill
/// collapsed to a single loot row (D5-56). The new `receipt_ts` column makes
/// the key `(kill_id, item_name, quantity, receipt_ts)` — one row per stored
/// receipt. The receipt timestamp is the finest identity the ledger retains:
/// same-second same-item twins already collapse in `item_transactions`
/// (second-granularity key), so one loot row there stays consistent with the
/// single stored receipt — an accepted limit, not a second defect.
///
/// Backfill assigns each legacy row the earliest matching ledger receipt in
/// the kill's 30-minute loot window (same match the link paths use); rows
/// with no matching receipt (pruned ledger, orphaned kill) pin to the kill's
/// `killed_at` so the new exact-match guard stays idempotent for them too.
fn migration_v94_kill_loot_receipt_identity(conn: &Connection) -> Result<()> {
    // Minimal-fixture guard (same as v91-v93): skip when the loot table is absent.
    let has_loot: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'enemy_kill_loot')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_loot {
        return Ok(());
    }
    conn.execute("ALTER TABLE enemy_kill_loot ADD COLUMN receipt_ts TEXT", [])?;
    let has_ledger: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'item_transactions')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    let has_kills: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'enemy_kills')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_ledger && has_kills {
        // Covering index for the receipt backfill below: without it the
        // correlated subquery falls back to idx_item_tx_char (character +
        // server only), re-scanning every row of the character's ledger per
        // loot row (observed: full-core spin, no WAL progress). Dropped after
        // the backfill: no permanent schema footprint.
        conn.execute(
            "CREATE INDEX IF NOT EXISTS tmp_tx_receipt_lookup
                 ON item_transactions(character_name, server_name, item_name, quantity, from_entity_id, timestamp)",
            [],
        )?;
        conn.execute(
            "UPDATE enemy_kill_loot SET receipt_ts = (
               SELECT MIN(it.timestamp)
                 FROM item_transactions it
                 JOIN enemy_kills k ON k.id = enemy_kill_loot.kill_id
                WHERE it.character_name = k.character_name
                  AND it.server_name = k.server_name
                  AND it.item_name = enemy_kill_loot.item_name
                  AND it.quantity = enemy_kill_loot.quantity
                  AND it.from_entity_id = CAST(k.enemy_entity_id AS INTEGER)
                  AND it.timestamp >= k.killed_at
                  AND it.timestamp <= datetime(k.killed_at, '+30 minutes')
             )
             WHERE receipt_ts IS NULL",
            [],
        )?;
        conn.execute(
            "UPDATE enemy_kill_loot SET receipt_ts = (
               SELECT k.killed_at FROM enemy_kills k WHERE k.id = enemy_kill_loot.kill_id
             )
             WHERE receipt_ts IS NULL",
            [],
        )?;
    }
    // Backfill done: drop the scaffolding index.
    conn.execute("DROP INDEX IF EXISTS tmp_tx_receipt_lookup", [])?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_kill_loot_receipt
             ON enemy_kill_loot(kill_id, item_name, quantity, receipt_ts)",
        [],
    )?;
    Ok(())
}

/// Migration V95: drop dead schema from replaced or never-built features
/// (decision 2026-11-25, writer/reader grep + live-DB census all zero rows).
///
/// - `chat_log_files` (+ `idx_chat_log_files_date`): legacy file tracking,
///   replaced by `log_file_positions` (v1). Sole live writer was the
///   `delete_all_chat_messages` wipe path; `get_chat_log_files` (chat_parser)
///   is filesystem discovery, unrelated, and stays.
/// - `survey_data_imports`: v16 data-sharing import tracking, never built —
///   no writers or readers outside the v16 migration itself. (v27 dropped
///   the sibling `survey_imports` table, not this one.)
/// - `survey_session_stats.import_id` (+ index): needs no statement — the
///   column died with its table in v27 on every DB that ran the chain
///   (linear versions: v95 entry implies v27 ran), and the index went with
///   it. A bare `DROP INDEX IF EXISTS` is kept so a re-appearing name can
///   never linger. (SQLite also refuses `DROP COLUMN` on a
///   REFERENCES-clause column, so a guarded ALTER would error rather
///   than clean — the v27 table drop is the cleanup.)
/// - `log_event` Tauri command surface is removed in the same change; the
///   `event_log` table stays (`get_recent_events` still reads it).
///   Re-introduction needs the feature rebuilt, not these rows.
fn migration_v95_drop_dead_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP INDEX IF EXISTS idx_survey_session_stats_import;
         DROP TABLE IF EXISTS survey_data_imports;
         DROP INDEX IF EXISTS idx_chat_log_files_date;
         DROP TABLE IF EXISTS chat_log_files;",
    )?;
    Ok(())
}

/// Migration V96: nullable `source_line_id` on the chat-loot ledger.
///
/// Same-second same-corpse receipts collapse at the ledger guards
/// (`insert_item_transaction_guarded`, `insert_json_receipt_guarded`):
/// log timestamps are second-granularity, so two genuine same-second
/// receipts are byte-identical on every compared column. The guards now
/// key replays on per-occurrence source-line identity instead of content
/// alone, and this column carries it (`"file:offset"` — the byte offset
/// of the line in its chat log file; chat logs are dated per-day files,
/// so a name scopes its offsets to one generation). TEXT: bare offsets
/// would collide across rotated files, and a hash would be opaque in the
/// DB the read-time join queries. Nullable with no backfill: pre-identity
/// rows stay `NULL` and keep legacy match-any collapse, so the first
/// post-upgrade rescan cannot duplicate history at the cost that legacy
/// genuine duplicates still collapse (accepted, documented at the guards).
/// (Per-occurrence, not per raw row: two byte-identical lines share one
/// raw `chat_messages` row under INSERT OR IGNORE but carry different
/// offsets — a rowid could not separate them, verified during review.)
fn migration_v96_item_ledger_source_line(conn: &Connection) -> Result<()> {
    // Minimal-fixture guard (same as v91-v94): skip when the ledger is absent.
    let has_ledger: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'item_transactions')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_ledger {
        return Ok(());
    }
    conn.execute(
        "ALTER TABLE item_transactions ADD COLUMN source_line_id TEXT",
        [],
    )?;
    Ok(())
}

/// Migration V97: nullable `source_line_id` on the favor event log.
///
/// Same collapse class as V96: log timestamps are second-granularity, so two
/// genuinely distinct same-second same-delta gifts are byte-identical on the
/// old `(character, server, npc, timestamp, delta)` key and the second
/// collapsed. The favor arm now keys replays on per-occurrence source-line
/// identity (`"file:offset"`, same stable id the ledger guards use), and this
/// column carries it. TEXT for the same reason as V96: bare offsets would
/// collide across rotated files, and a hash would be opaque in the DB.
/// Nullable with no backfill: pre-identity rows stay `NULL` and keep
/// match-any collapse (the writer guard skips a stamped line onto a `NULL`
/// row), so the first post-upgrade rescan cannot duplicate history — at the
/// accepted cost that a legacy genuine duplicate still collapses, documented
/// at the favor arm. No backfill is possible either way: the line identity
/// of already-stored rows is unrecoverable.
///
/// The old key is a PRIMARY KEY, which SQLite cannot drop by ALTER, and a
/// plain UNIQUE index would treat `NULL`s as distinct (V93 lesson: rescans
/// would re-insert legacy rows forever). So the table is rebuilt without a
/// PK and the key becomes a `COALESCE(source_line_id, '')` expression index:
/// legacy `NULL` rows collapse among themselves exactly like the old PK,
/// while stamped lines go per-occurrence. Copy is exact: the old PK implies
/// the new key, so every legacy row survives the rebuild. Fresh databases
/// need no separate CREATE edit — they run the whole chain, V91 creating the
/// table and this migration rebuilding it, same as V96's ALTER-over-V15.
fn migration_v97_favor_source_line(conn: &Connection) -> Result<()> {
    // Minimal-fixture guard (same as v91-v96): skip when favor_events absent.
    let has_favor: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'favor_events')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_favor {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE favor_events_new (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            npc_key TEXT NOT NULL,
            timestamp TEXT NOT NULL,
            delta REAL NOT NULL,
            source_line_id TEXT
        );
        INSERT INTO favor_events_new
            (character_name, server_name, npc_key, timestamp, delta, source_line_id)
            SELECT character_name, server_name, npc_key, timestamp, delta, NULL
              FROM favor_events;
        DROP TABLE favor_events;
        ALTER TABLE favor_events_new RENAME TO favor_events;
        CREATE UNIQUE INDEX idx_favor_events_line
            ON favor_events(character_name, server_name, npc_key, timestamp, delta,
                            COALESCE(source_line_id, ''));",
    )?;
    Ok(())
}

/// Migration V98: normalize stored timestamps to the space-format naive-UTC contract.
///
/// Census 2026-11-24: three families coexist — space-format naive UTC
/// (`2026-04-13 22:01:42`, the chat pipeline, what every SQL predicate
/// assumes), RFC3339 (`2026-05-02T03:59:25.322+00:00`, written by later
/// modules), and time-only legacy (`19:29:10`, Player.log era). Two
/// columns mix the first two (`garden_almanac_history.*` 30/15/45 T vs 6/2/8
/// space, `words_of_power.discovered_at` 419 T vs 10 space): at string
/// position 10 a space (0x20) sorts before `T` (0x54), so same-day T-rows
/// misorder against space rows (history `ORDER BY captured_at DESC`, WoP
/// `ORDER BY discovered_at DESC`) and fixed-format Rust parses dropped the
/// other family.
///
/// This migration rewrites the T-family in place —
/// `substr(replace(col, 'T', ' '), 1, 19)` — across every census column that
/// carries event time. The rewrite is lossless for everything the writers
/// produce: the contract is second-granularity and every RFC3339 writer is
/// UTC, so the offset is always `+00:00`/`Z` and the fraction is
/// sub-second noise below key granularity. Time-only rows are intentionally
/// untouched: their date is unrecoverable, and inventing one would silently
/// corrupt ordering — the window predicates that must match them are
/// family-aware instead (`latest_eligible_kill_id`,
/// `link_kill_loot_for_kill`). Writers normalize at the edge going forward
/// (`normalize_contract_ts` in `game_state_commands.rs`).
fn migration_v98_timestamp_space_contract(conn: &Connection) -> Result<()> {
    // (table, column) pairs carrying event time, per the census. Space and
    // time-only rows contain no 'T' and never match the filter; NULLs never
    // match LIKE.
    const COLUMNS: &[(&str, &str)] = &[
        ("enemy_kills", "killed_at"),
        ("enemy_kill_loot", "receipt_ts"),
        ("item_transactions", "timestamp"),
        ("garden_almanac", "captured_at"),
        ("garden_almanac", "event_start"),
        ("garden_almanac", "event_end"),
        ("garden_almanac_history", "captured_at"),
        ("garden_almanac_history", "event_start"),
        ("garden_almanac_history", "event_end"),
        ("harvest_almanac", "captured_at"),
        ("harvest_almanac", "event_start"),
        ("harvest_almanac", "event_end"),
        ("words_of_power", "discovered_at"),
        ("corpse_extracts", "extracted_at"),
        ("farming_sessions", "start_time"),
        ("farming_sessions", "end_time"),
        ("stall_events", "event_timestamp"),
        ("stall_events", "event_at"),
        ("stall_events", "log_timestamp"),
    ];
    for (table, column) in COLUMNS {
        // Minimal-fixture guard (same as v80/v96/v97): skip absent tables,
        // and absent columns on partial-shape fixtures.
        let has_column: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
                [table, column],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_column {
            continue;
        }
        // Table/column names come from the fixed const list above (never user
        // input), so `format!` here carries no injection shape; the SQL-prepare
        // gate skips dynamic table names by design.
        let sql = format!(
            "UPDATE {table} SET {column} = substr(replace({column}, 'T', ' '), 1, 19) \
             WHERE {column} LIKE '%T%'"
        );
        conn.execute(&sql, [])?;
    }
    Ok(())
}

/// Migration V99: drop the `enemy_kill_loot` link table (read-time join).
///
/// Mine-scope loot readers no longer read persisted links: they join
/// `item_transactions` receipts to `enemy_kills` read-time on identity +
/// the inclusive 30-minute window (see `kill_receipt_join_on` in
/// `kill_tracking_commands.rs`). The table, its `receipt_ts` column (v94),
/// and both `idx_kill_loot_*` indexes die here; the v94 backfills are
/// retired with them (their product was `receipt_ts` values the join
/// computes live). Fresh DBs CREATE (v45) then DROP the table — accepted,
/// same as the v95 drop precedent; v45/v48/v94 stay in the chain untouched.
///
/// The permanent covering index is this slice's doing: v94's `tmp_*` index
/// was dropped after backfill, and the live ledger's (char,server) index
/// alone re-scans the character's ledger per kill. Column order mirrors
/// the join predicate (equality cols first, timestamp last). The kills
/// side is already covered (`idx_enemy_kills_dedup`,
/// `idx_enemy_kills_name_zone`, `idx_enemy_kills_entity`).
fn migration_v99_drop_kill_loot_link_table(conn: &Connection) -> Result<()> {
    conn.execute_batch("DROP TABLE IF EXISTS enemy_kill_loot;")?;
    // Minimal-fixture guard (same as v94/v96/v97): skip the index when the
    // ledger table is absent. In the real chain v15 always created it.
    let has_ledger: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'item_transactions')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_ledger {
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_item_tx_kill_join
                 ON item_transactions(character_name, server_name, from_entity_id, timestamp)",
            [],
        )?;
    }
    Ok(())
}

/// Migration V100: drop the dead `player_prev_ingests.loot_added` column.
///
/// Disposition: dead-at-birth. The column was created in V48 alongside
/// `kills_added` but never written and never read — no writer or reader
/// exists anywhere in the tree (only the V48 CREATE mentions it). SQLite
/// cannot DROP COLUMN on older versions carried by this chain, so the
/// table is rebuilt without the column following the V97 precedent:
/// CREATE-without-column, exact copy, drop, rename.
///
/// The rebuild preserves every surviving column (`content_hash` stays the
/// PRIMARY KEY; `source_path`, `ingested_at`, `kills_added` copy over) and
/// carries no indexes (the table never had any beyond the PK, which the
/// CREATE restores). Fresh DBs CREATE (v48) then rebuild — accepted, same
/// as the v95/v97/v99 drop precedents; v48 stays in the chain untouched.
fn migration_v100_drop_player_prev_loot_added(conn: &Connection) -> Result<()> {
    // Minimal-fixture guard (same as v80/v96/v97/v98/v99): skip when the
    // ingest-tracking table is absent.
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'player_prev_ingests')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok(());
    }
    // Re-runs (and already-migrated DBs reaching this fn directly) are
    // no-ops once the column is gone.
    let has_column: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('player_prev_ingests') WHERE name = 'loot_added')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_column {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE player_prev_ingests_new (
            content_hash TEXT PRIMARY KEY,
            source_path TEXT,
            ingested_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            kills_added INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO player_prev_ingests_new
            (content_hash, source_path, ingested_at, kills_added)
            SELECT content_hash, source_path, ingested_at, kills_added
              FROM player_prev_ingests;
        DROP TABLE player_prev_ingests;
        ALTER TABLE player_prev_ingests_new RENAME TO player_prev_ingests;",
    )?;
    Ok(())
}

/// Migration V101: per-award XP ledger + snapshot anchor on `game_state_skills`.
///
/// Chat XP awards are increments sharing one column with snapshot absolute XP,
/// guarded only by a recency timestamp — so an out-of-order older award was
/// indistinguishable from a replay and dropped, and two same-second same-level
/// awards matched neither WHERE arm (only the first applied). A blind `>=`
/// is not the fix: replayed awards would double-count.
///
/// This migration lands the schema half of the identity fix (writers in
/// `apply_chat_xp_award`, seeder in `seed_game_state_from_snapshot`):
/// - `chat_xp_awards`: the applied-award identity — one row per
///   (character, server, skill, timestamp, xp, level). A replay or twin
///   finds its row and skips; a same-second or out-of-order award with a
///   distinct identity applies. Same-timestamp same-xp same-level pairs
///   stay one row: second-granularity logs give no key separating a
///   genuine duplicate from its own replay (accepted limit, documented at
///   the writer; English non-level XP lines carry no writer, so the only
///   same-content same-second pairs observable are twin-or-replay).
/// - `game_state_skills.xp_snapshot_at`: the snapshot anchor — the export
///   timestamp (space-normalized, same shape as the currency anchor) that
///   last seeded the row's absolute `xp`. A same-level award at or before
///   the anchor is already inside the absolute and drops; newer awards
///   accumulate on top. Level-ups win regardless (chat stays authoritative
///   that the level was reached).
///
/// The anchor backfills from `last_confirmed_at` (space-normalized): every
/// pre-upgrade award at or before it is either already counted (replays
/// collapse on the ledger or the anchor) or was dropped by the old recency
/// guard (stays dropped — consistent), while newer awards flow through the
/// ledger. The backfill only fills `NULL`s, so re-runs keep newer anchors.
fn migration_v101_xp_award_ledger(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_xp_awards (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            skill_id INTEGER NOT NULL,
            awarded_at TEXT NOT NULL,
            xp INTEGER NOT NULL,
            level INTEGER NOT NULL,
            PRIMARY KEY (character_name, server_name, skill_id, awarded_at, xp, level)
        );",
    )?;
    // Minimal-fixture guard (same as v96/v97/v100): skip the column when the
    // skills table is absent. In the real chain v1/v33 always created it.
    let has_skills: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'game_state_skills')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_skills {
        return Ok(());
    }
    // Re-runs (and already-migrated DBs reaching this fn directly) are
    // no-ops once the column exists.
    let has_column: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('game_state_skills') WHERE name = 'xp_snapshot_at')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_column {
        conn.execute(
            "ALTER TABLE game_state_skills ADD COLUMN xp_snapshot_at TEXT",
            [],
        )?;
    }
    // Anchor every unanchored row at its latest confirmation: same
    // normalization as the v98 contract (space-format, second-granularity).
    conn.execute(
        "UPDATE game_state_skills SET xp_snapshot_at = substr(replace(last_confirmed_at, 'T', ' '), 1, 19)
         WHERE xp_snapshot_at IS NULL",
        [],
    )?;
    Ok(())
}

/// Migration V102: drop the `garden_almanac_history` append-only log.
///
/// Disposition: dead surface. Every import appended one row per season and
/// nothing ever read them back — no reader, no widget, no FE caller (only
/// the v41 CREATE, the import INSERT, and the delete-path seed listed it).
/// The table, grown forever with zero consumers, dies here; both
/// `idx_garden_almanac_history_*` indexes die with it. Fresh DBs CREATE
/// (v41) then DROP the table — accepted, same as the v95/v99 drop
/// precedents; v41 stays in the chain untouched. The snapshot table is
/// untouched, and the v82 placeholder sweep keeps working: its per-table
/// deletes are sqlite_master-guarded, so the absent table skips instead of
/// failing.
fn migration_v102_drop_garden_almanac_history(conn: &Connection) -> Result<()> {
    conn.execute_batch("DROP TABLE IF EXISTS garden_almanac_history;")?;
    Ok(())
}

/// Migration V103: per-event council ledger (`council_events`).
///
/// The council wealth history view (plan `docs/plans/owned-quantity-tracking.md`,
/// "Council ledger contract", triggered 2026-11-27) needs per-event wallet deltas:
/// `currency_estimate` (v56) keeps only a running anchor + `delta_since`, so no
/// range query over existing rows could answer "councils in window W". This
/// table is that ledger — one row per observed accrual event.
///
/// Key shape follows the v97 `favor_events` precedent: no PRIMARY KEY, a plain
/// UNIQUE index would treat NULLs as distinct and rescans would reduplicate,
/// so the `COALESCE(source_line_id, '')` expression key keeps legacy NULL
/// rows collapsing among themselves. `event_ts` is space-format naive UTC (the
/// v98 contract); writers normalize at the edge via `normalize_contract_ts`
/// (`game_state_commands.rs`) so ordering never mixes `T` and space families.
/// No backfill: pre-existing rows are unrecoverable line identities, same
/// accepted limit as v96/v97. Lifecycle: `SCOPED_TABLES` (delete + rename
/// coverage), never `PURGE_TABLES` (time-series are not age-purged, same as
/// `favor_events` / `chat_xp_awards`).
fn migration_v103_council_event_ledger(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS council_events (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            event_ts TEXT NOT NULL,
            delta INTEGER NOT NULL,
            kind TEXT NOT NULL,
            source_line_id TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_council_events_line ON council_events(
            character_name, server_name, event_ts, delta, kind,
            COALESCE(source_line_id, ''));
        CREATE INDEX IF NOT EXISTS idx_council_events_char_ts
            ON council_events(character_name, server_name, event_ts);",
    )?;
    Ok(())
}

/// Migration V104: per-accept quest ledger (`quest_accepts`).
///
/// Since the 2026-11-16 game update, accepting a quest writes one chat-log
/// line naming it (`[JSON:StartQuest] {"QuestId":N}`) — the giver screen no
/// longer names the quest in Player.log. This table is that ledger: one row
/// per observed accept.
///
/// Key shape follows the v97/v103 precedent: no PRIMARY KEY, a plain UNIQUE
/// index whose `COALESCE(source_line_id, '')` keeps legacy NULL rows
/// collapsing among themselves. `accepted_at` is space-format naive UTC
/// (the v98 contract). `quest_name` is best-effort at write time (CDN
/// `quest_<id>` → `Name`, else the daily fallback maps in
/// `quest_names.rs`); NULL means unresolved-at-write and stays id-only,
/// honestly, never dropped. No backfill: pre-existing accepts are
/// unrecoverable line identities, same accepted limit as v96/v97/v103.
/// Lifecycle: `SCOPED_TABLES` (delete + rename coverage), never
/// `PURGE_TABLES` (time-series are not age-purged, same as `favor_events` /
/// `council_events` / `chat_xp_awards`).
fn migration_v104_quest_accept_ledger(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS quest_accepts (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            accepted_at TEXT NOT NULL,
            quest_id INTEGER NOT NULL,
            quest_name TEXT,
            source_line_id TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_quest_accepts_line ON quest_accepts(
            character_name, server_name, accepted_at, quest_id,
            COALESCE(source_line_id, ''));
        CREATE INDEX IF NOT EXISTS idx_quest_accepts_char_ts
            ON quest_accepts(character_name, server_name, accepted_at);",
    )?;
    Ok(())
}

/// Migration V113: per-completion quest ledger (`quest_completions`).
///
/// Mirrors the v104 `quest_accepts` ledger for the completion twin:
/// `[JSON:CompleteQuest] {"QuestId":N}` is live in Chat.log (11 sightings
/// in a 2026-12-25 catch-up scan; shape frozen in the replay-guard
/// fixture) but had no parser variant, so completion timestamps — the
/// input repeatable-quest cooldowns need — did not exist. Same key shape
/// as v104: no PRIMARY KEY, plain UNIQUE index over
/// `COALESCE(source_line_id, '')`, `completed_at` space-format naive UTC,
/// best-effort `quest_name` at write time (NULL = id-only). No backfill:
/// pre-existing completions are unrecoverable line identities, same
/// accepted limit as v96/v97/v103/v104. Lifecycle: `SCOPED_TABLES` in
/// `setup_commands.rs` (delete + rename coverage), never PURGE.
fn migration_v113_quest_completion_ledger(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS quest_completions (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            completed_at TEXT NOT NULL,
            quest_id INTEGER NOT NULL,
            quest_name TEXT,
            source_line_id TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_quest_completions_line ON quest_completions(
            character_name, server_name, completed_at, quest_id,
            COALESCE(source_line_id, ''));
        CREATE INDEX IF NOT EXISTS idx_quest_completions_char_ts
            ON quest_completions(character_name, server_name, completed_at);",
    )?;
    Ok(())
}

/// Migration V114: stable client id for idempotent user timer inserts.
///
/// A lost IPC response after a committed `save_user_timer` insert used to
/// leave the frontend with no adopted row id; the next retry sent `id = null`
/// again and inserted a duplicate. `client_id` is a frontend-generated stable
/// key (persisted in the identity-scoped cache) so inserts upsert by
/// (character, server, client_id) instead of blindly inserting.
fn migration_v114_user_timer_client_id(conn: &Connection) -> Result<()> {
    // Minimal-fixture guard: skip when user_timers is absent (some tests
    // construct partial schemas and run migrations forward from a checkpoint).
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'user_timers')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok(());
    }
    conn.execute_batch(
        "ALTER TABLE user_timers ADD COLUMN client_id TEXT;
         CREATE UNIQUE INDEX IF NOT EXISTS idx_user_timers_client_id
            ON user_timers(character_name, server_name, client_id)
            WHERE client_id IS NOT NULL;",
    )?;
    Ok(())
}

/// Migration V105: carry item rarity on `game_state_storage` rows.
///
/// The storage seed writers copy rarity from `character_snapshot_items`, but
/// rows written before that field was seeded have no way to recover it from
/// the game state alone. Fill the new nullable column from the snapshot
/// history, matching on character/server/vault/item name/item type. Several
/// snapshots can describe the same stack; the newest one with a known rarity
/// wins (timestamp, then item id), so the backfill is deterministic. Rows
/// that already carry a value are never overwritten — a later import or a
/// manual correction stays authoritative.
/// Existing installs that passed v1 never received `character_snapshot_items.rarity`;
/// add it here before any read, independent of whether storage exists.
/// Twin stacks are paired by the writers' synthetic instance id: row number
/// over the filtered snapshot, with `instance_id = -rn`.
fn migration_v105_storage_item_rarity(conn: &Connection) -> Result<()> {
    let has_items_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshot_items')",
            [],
            |r| r.get(0),
        )?;
    if has_items_table {
        let has_snapshot_rarity: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('character_snapshot_items') WHERE name = 'rarity')",
                [],
                |r| r.get(0),
            )?;
        if !has_snapshot_rarity {
            conn.execute(
                "ALTER TABLE character_snapshot_items ADD COLUMN rarity TEXT",
                [],
            )?;
        }
    }

    // Old importers parsed no Rarity, so upgraded snapshots hold NULLs even
    // though their raw_json still carries the values. Replay each stored
    // report with v81's ordinal matching before the storage backfill reads
    // these rows. One-time cost is bounded by the stored snapshots.
    let has_snapshots: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshot_items')
                AND EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_item_snapshots')",
            [],
            |r| r.get(0),
        )?;
    if has_snapshots {
        let snapshots: Vec<(i64, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, raw_json FROM character_item_snapshots WHERE raw_json IS NOT NULL",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (snapshot_id, raw_json) in snapshots {
            let parsed: serde_json::Value = match serde_json::from_str(&raw_json) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let items = match parsed.get("Items").and_then(|v| v.as_array()) {
                Some(items) => items,
                None => continue,
            };
            let mut ordinals: std::collections::HashMap<(i64, String), i64> =
                std::collections::HashMap::new();
            for item in items {
                let type_id = match item.get("TypeID").and_then(|v| v.as_i64()) {
                    Some(id) => id,
                    None => continue,
                };
                let vault = item
                    .get("StorageVault")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let key = (type_id, vault.to_string());
                let ordinal = ordinals.entry(key).or_insert(0);
                let offset = *ordinal;
                // Increment for every entry, even one with no Rarity, so the
                // Nth entry keeps matching the Nth stored row as in v81.
                *ordinal += 1;
                let rarity = match item.get("Rarity").and_then(|v| v.as_str()) {
                    Some(r) => r,
                    None => continue,
                };
                conn.execute(
                    "UPDATE character_snapshot_items
                        SET rarity = COALESCE(rarity, ?1)
                      WHERE id = (
                          SELECT id FROM character_snapshot_items
                           WHERE item_snapshot_id = ?2 AND type_id = ?3 AND storage_vault = ?4
                           ORDER BY id LIMIT 1 OFFSET ?5
                      )",
                    rusqlite::params![rarity, snapshot_id, type_id, vault, offset],
                )?;
            }
        }
    }

    let has_storage: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'game_state_storage')",
            [],
            |r| r.get(0),
        )?;
    if !has_storage {
        return Ok(());
    }

    // Direct re-runs (and already-migrated fixture DBs) must not re-add it.
    let has_column: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('game_state_storage') WHERE name = 'rarity')",
            [],
            |r| r.get(0),
        )?;
    if !has_column {
        conn.execute("ALTER TABLE game_state_storage ADD COLUMN rarity TEXT", [])?;
    }

    if !has_snapshots {
        return Ok(());
    }

    conn.execute(
        "WITH numbered AS (
            SELECT cis.character_name, cis.server_name, cis.snapshot_timestamp,
                   csi.item_snapshot_id, csi.id AS item_id, csi.storage_vault,
                   csi.type_id, csi.item_name, csi.rarity,
                   ROW_NUMBER() OVER (PARTITION BY csi.item_snapshot_id ORDER BY csi.id) AS rn
              FROM character_snapshot_items AS csi
              JOIN character_item_snapshots AS cis ON cis.id = csi.item_snapshot_id
             WHERE csi.storage_vault != '' AND csi.is_in_inventory = 0
         ), ranked AS (
            SELECT character_name, server_name, storage_vault, type_id, item_name, rn, rarity,
                   ROW_NUMBER() OVER (
                     PARTITION BY character_name, server_name, storage_vault, type_id, item_name, rn
                     ORDER BY snapshot_timestamp DESC, item_snapshot_id DESC, item_id DESC
                   ) AS pick
              FROM numbered
             WHERE rarity IS NOT NULL
         ), latest AS (
            SELECT character_name, server_name, storage_vault, type_id, item_name, rn, rarity
              FROM ranked
             WHERE pick = 1
         )
         UPDATE game_state_storage AS gss
            SET rarity = (
                SELECT latest.rarity FROM latest
                 WHERE latest.character_name = gss.character_name
                   AND latest.server_name = gss.server_name
                   AND latest.storage_vault = gss.vault_key
                   AND latest.item_name = gss.item_name
                   AND latest.type_id IS gss.item_type_id
                   AND latest.rn = -gss.instance_id
            )
          WHERE gss.rarity IS NULL
            AND EXISTS (
                SELECT 1 FROM latest
                 WHERE latest.character_name = gss.character_name
                   AND latest.server_name = gss.server_name
                   AND latest.storage_vault = gss.vault_key
                   AND latest.item_name = gss.item_name
                   AND latest.type_id IS gss.item_type_id
                   AND latest.rn = -gss.instance_id
            )",
        [],
    )?;
    Ok(())
}

/// Migration V106: replay VIP NPC favor details from stored report JSON.
///
/// V76 added these four columns without a backfill; re-importing a duplicate
/// character report returns early, so pre-V76 new-format reports would carry
/// NULLs forever. Replay each affected snapshot's own `NPCs` object, filling
/// only NULL cells. `gifts_this_week` is owned by the V91 backfill and is
/// deliberately untouched. Minimal fixtures without either table are skipped;
/// malformed JSON or a missing `NPCs` object skip only that snapshot, while
/// SQLite errors propagate.
fn migration_v106_npc_favor_details_replay(conn: &Connection) -> Result<()> {
    let has_tables: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshots')
                AND EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_npc_favor')",
            [],
            |r| r.get(0),
        )?;
    if !has_tables {
        return Ok(());
    }

    let pending: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT cs.id, cs.raw_json FROM character_snapshots cs
             JOIN character_npc_favor cnf ON cnf.snapshot_id = cs.id
             WHERE (cnf.favor IS NULL OR cnf.councils_spent_at_vendor IS NULL
                    OR cnf.vendor_reset_time IS NULL OR cnf.player_notes IS NULL)
               AND cs.raw_json IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for (snapshot_id, raw_json) in pending {
        let parsed: serde_json::Value = match serde_json::from_str(&raw_json) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let npcs = match parsed.get("NPCs").and_then(|v| v.as_object()) {
            Some(npcs) => npcs,
            None => continue,
        };
        for (npc_key, npc) in npcs {
            let favor = npc.get("Favor").and_then(|v| v.as_f64());
            let councils = npc
                .get("CouncilsSpent")
                .or_else(|| npc.get("CouncilsSpentAtVendor"))
                .and_then(|v| v.as_i64());
            let vendor_reset = npc.get("VendorResetTime").and_then(|v| v.as_str());
            let player_notes = npc.get("PlayerNotes").and_then(|v| v.as_str());
            if favor.is_none()
                && councils.is_none()
                && vendor_reset.is_none()
                && player_notes.is_none()
            {
                continue;
            }
            conn.execute(
                "UPDATE character_npc_favor
                    SET favor = COALESCE(favor, ?1),
                        councils_spent_at_vendor = COALESCE(councils_spent_at_vendor, ?2),
                        vendor_reset_time = COALESCE(vendor_reset_time, ?3),
                        player_notes = COALESCE(player_notes, ?4)
                  WHERE snapshot_id = ?5 AND npc_key = ?6",
                rusqlite::params![
                    favor,
                    councils,
                    vendor_reset,
                    player_notes,
                    snapshot_id,
                    npc_key
                ],
            )?;
        }
    }
    Ok(())
}

/// Migration V79: collapse `player_milking_log` tz twins (corrected).
///
/// offset while the archive backfill used each file's *own login-line* offset.
/// When the two disagreed (scan before any login line set the settings), the
/// same line produced two rows whose `milked_at` instants differ by exactly
/// the offset disagreement — the v72 UNIQUE key compares stamped text, so it
/// could not collapse them. The scan now prefers the file offset (same source
/// as the backfill). This migration deletes, per same-key group, every row
/// whose instant is an exact whole-hour multiple (1–12h) *below* a surviving
/// row's instant. Assumption: the buggy writer stamped early (settings at the
/// UTC default while the file offset was behind UTC), so the later instant is
/// the file-offset truth — verified on the originating DB (196/196 pairs at
/// exactly 5h, kept rows all carry file-offset stamps). Genuine milkings
/// spaced to the second on whole-hour boundaries would also collapse; none
/// existed there, and the group keeps a row either way, never zero.
fn migration_v79_milking_tz_twins_corrected(conn: &Connection) -> Result<()> {
    // Minimal test fixtures (e.g. the roulette v77 test) build only the
    // tables they need — skip when the milking log is absent.
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'player_milking_log')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok(());
    }
    conn.execute_batch(
        "DELETE FROM player_milking_log AS twin
          WHERE EXISTS (
                SELECT 1 FROM player_milking_log AS orig
                 WHERE orig.character_name = twin.character_name
                   AND orig.server_name = twin.server_name
                   AND orig.direction = twin.direction
                   AND orig.other_player = twin.other_player
                   AND orig.id != twin.id
                   AND (strftime('%s', orig.milked_at) - strftime('%s', twin.milked_at)) % 3600 = 0
                   AND (strftime('%s', orig.milked_at) - strftime('%s', twin.milked_at)) BETWEEN 3600 AND 43200
          );",
    )?;
    Ok(())
}

/// Migration V72: one row per milking *event*, not per ingestion.
///
/// `player_milking_log` rows are now stamped with the event's own time and both
/// the live path and the Chat.log backfill can see the same line (a catch-up
/// replay re-reads, and a backfill rescans archives). Without a key those become
/// duplicate rows and the widget's counter double-counts, so add the same
/// `INSERT OR IGNORE` identity the pooping log uses. Existing exact duplicates
/// (same character/server/direction/other/datetime) collapse to the lowest id.
fn migration_v72_milking_dedup(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM player_milking_log
          WHERE id NOT IN (
                SELECT MIN(id) FROM player_milking_log
                 GROUP BY character_name, server_name, direction, other_player, milked_at
          );
         CREATE UNIQUE INDEX IF NOT EXISTS idx_player_milking_event
             ON player_milking_log(character_name, server_name, direction, other_player, milked_at);",
    )?;
    Ok(())
}

/// Migration V71: Player pooping log — one row per `[Combat] Name: Poop on
/// Target!` line (the cow-curse "Poop" ability; the Dungcrafting skill's
/// xp_table is literally `Pooping`). Powers the lifetime count on the
/// Character → Stats card.
///
/// `pooped_at` holds the chat log's **local wall-clock** timestamp, not UTC:
/// the live tail and the chat-log backfill must agree on the dedup key, and the
/// chat backfill never converts to UTC (same convention as the Combat Wisdom
/// store). The UNIQUE key makes `INSERT OR IGNORE` idempotent, so re-running
/// the backfill re-counts nothing.
fn migration_v71_player_pooping_log(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_pooping_log (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             target_name TEXT NOT NULL,
             pooped_at TEXT NOT NULL,
             UNIQUE(character_name, server_name, pooped_at, target_name)
         );
         CREATE INDEX IF NOT EXISTS idx_player_pooping_char
             ON player_pooping_log(character_name, server_name, pooped_at);",
    )?;
    Ok(())
}

/// Migration V69: composite `(channel, timestamp)` index for the "messages
/// around a target" query, which filters one channel by a timestamp range and
/// orders by timestamp. The single-column `idx_chat_messages_channel` forced a
/// temp-B-tree sort of the entire channel per neighbour scan; this index turns
/// each scan into an ordered range seek (near-instant even for 50k-row channels).
fn migration_v69_chat_channel_timestamp_index(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_chat_messages_channel_timestamp
            ON chat_messages(channel, timestamp);",
    )?;
    Ok(())
}

/// Migration V70: canonicalise the food category tokens already on disk.
///
/// CDN 486 spells instant snacks `"Instant Snack"` (built from the
/// `Food_Effect_Level_InstantSnack` string) where earlier CDN data used
/// `"Instant-Snack"`. `insert_foods` canonicalises the token itself now, but the
/// `foods` table is only rebuilt on a CDN persist, so rewrite the stored rows —
/// `gourmandStore` matches the hyphenated spelling and silently drops every row
/// that carries a space (57 foods, including the whole Instant-Snacks section).
///
/// `cdn_version` is deliberately left alone: the backfill repairs the existing
/// data in place, and the next persist writes canonical tokens anyway.
fn migration_v70_canonical_food_categories(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "UPDATE foods
            SET food_category = 'Instant-Snack'
          WHERE food_category <> 'Instant-Snack'
            AND REPLACE(REPLACE(REPLACE(LOWER(food_category), '-', ''), ' ', ''), '_', '') = 'instantsnack';",
    )?;
    Ok(())
}

/// Migration V67: where each food comes from (Gourmand tracker source filter).
///
/// `source_kinds` and `craft_skills` are JSON arrays derived during CDN
/// ingestion by `game_data::food_sources` — see `insert_foods`. Both are
/// populated only by a CDN persist, and `persist_cdn_data` is skipped on
/// startup when the stored `cdn_version` already matches the loaded data, so
/// clear `cdn_version` here to force one rebuild. Existing rows keep the `[]`
/// default until that runs; if the CDN fails to load, the old rows stay in
/// place exactly as before.
fn migration_v67_food_sources(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE foods ADD COLUMN source_kinds TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE foods ADD COLUMN craft_skills TEXT NOT NULL DEFAULT '[]';
         DELETE FROM cdn_version;",
    )?;
    Ok(())
}

/// Migration V66: the Emotion-Harvesting Almanac (the `AlmanacPriestHarvesting`
/// NPC in Statehelm) — which monsters are the day's harvesting foci. Mirrors
/// `garden_almanac`: the whole snapshot is replaced on each read, so no unique
/// index is needed. The almanac names a monster but no zone, so `zone_name` is
/// deliberately absent — the widget resolves zones from the kill database.
fn migration_v66_harvest_almanac(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS harvest_almanac (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            monster_name TEXT NOT NULL,
            description TEXT,
            event_start TEXT,
            event_end TEXT,
            is_current INTEGER NOT NULL DEFAULT 0,
            captured_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_harvest_almanac_char_server
            ON harvest_almanac(character_name, server_name);",
    )?;
    Ok(())
}

/// Migration V65: the player's own casino arena bets (drives the Arena widget's
/// "Betting Rate" + P&L). Parsed from `Player.log` NPC 5712 talk screens; each
/// resolved bet records the pick, opponent, wager, payout, and whether it won.
/// Idempotent via the unique index — re-ingested from the Player.log backfill,
/// the same bet dedups on (placed_at, pick).
fn migration_v65_arena_bets(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS arena_bets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            placed_at TEXT NOT NULL,
            pick TEXT NOT NULL,
            opponent TEXT NOT NULL,
            wager INTEGER NOT NULL,
            payout INTEGER NOT NULL,
            won INTEGER NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_arena_bets_dedup
            ON arena_bets(placed_at, pick);",
    )?;
    Ok(())
}

/// Migration V64: casino arena fight outcomes (drives the Arena dashboard
/// widget's fighter rankings + head-to-head matchup matrix). Kuzavek narrates
/// each match on the `[NPC Chatter]` channel; we record the matchup and winner
/// only (the player's wager lives in Player.log and isn't tracked here).
/// Idempotent via the unique index — the same match re-ingested from chat
/// backfill dedups on (fought_at, fighter_a, fighter_b).
fn migration_v64_arena_matches(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS arena_matches (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            fought_at TEXT NOT NULL,
            fighter_a TEXT NOT NULL,
            fighter_b TEXT NOT NULL,
            winner TEXT NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_arena_dedup
            ON arena_matches(fought_at, fighter_a, fighter_b);",
    )?;
    Ok(())
}

/// Migration V61: recorded poems (Chat Logs → Poems tab).
///
/// Poems recited by other players via `Poem by X` NPC talk screens are captured
/// globally — they are *not* character-scoped, so the same poem heard by any
/// character (or heard more than once) is stored a single time. The
/// UNIQUE(author, title, content) index drives that dedup via INSERT OR IGNORE,
/// so re-scanning a Player.log never produces duplicate rows. The
/// `recorded_by_*` columns retain which character/server first captured the poem
/// for reference only.
fn migration_v61_poems(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS poems (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            author TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            recorded_at TEXT NOT NULL,
            recorded_by_character TEXT,
            recorded_by_server TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            UNIQUE(author, title, content)
        );
        CREATE INDEX IF NOT EXISTS idx_poems_recorded_at
            ON poems(recorded_at DESC);
        CREATE INDEX IF NOT EXISTS idx_poems_author
            ON poems(author);",
    )?;
    Ok(())
}

/// Migration V62: purge Xogrite Chunks mis-filed as monster loot.
///
/// Xogrite Chunks are gathered from ground nodes (Povus caves), never dropped by
/// a corpse. A parser bug attributed any `ProcessRemoveLoot` to whatever
/// `Search Corpse of X` window was still inside its 30s lifetime, so Xogrite
/// gathered seconds after a nearby kill was filed under that monster (e.g. under
/// "Aktaari Royal Guard"). The parser is fixed to require a *fresh* corpse search
/// (see `CORPSE_LOOT_MAX_SEARCH_AGE_SECS` in `player_event_parser.rs`); this
/// removes the rows the old code already wrote.
///
/// Only the loot rows are deleted — the `enemy_kills` denominators are genuine
/// kills and stay. Match both the internal name (own tracking) and the display
/// name (imported CSV/shared data). Idempotent: a no-op once clean.
fn migration_v62_purge_misattributed_xogrite(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM enemy_kill_loot
             WHERE item_name IN ('XogriteChunk', 'Xogrite Chunk');
         DELETE FROM imported_enemy_kill_loot_agg
             WHERE item_name IN ('XogriteChunk', 'Xogrite Chunk');",
    )?;
    Ok(())
}

/// Migration V60: index survey-attributed item transactions by their
/// `survey_use_id`.
///
/// The survey tracker's loot/economics/analytics queries join
/// `item_transactions` to `survey_uses` on
/// `CAST(json_extract(source_details,'$.survey_use_id') AS INTEGER)`. That
/// expression can't use any existing index, so every such query full-scanned
/// the entire ledger computing JSON per row — and the loot-summary query's
/// correlated `NOT EXISTS` sub-select made it effectively O(N²). On a real
/// 53k-transaction / 1481-use session this took ~20s per call, run while the
/// global coordinator mutex was held, which froze log ingestion and the UI.
///
/// We materialize the extracted id as a VIRTUAL generated column and index
/// it (partial — only the survey-attributed rows). The column recomputes
/// automatically whenever `source_details` changes, so it stays correct with
/// no write-path changes. Measured: the loot-summary query drops from ~20s to
/// ~25ms (identical results). The column is VIRTUAL (computed on read) so it
/// costs no table storage; the index holds the small set of non-NULL ids.
fn migration_v60_survey_use_id_index(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE item_transactions ADD COLUMN survey_use_id INTEGER
             GENERATED ALWAYS AS
             (CAST(json_extract(source_details, '$.survey_use_id') AS INTEGER))
             VIRTUAL;
         CREATE INDEX IF NOT EXISTS idx_item_tx_survey_use
             ON item_transactions(survey_use_id)
             WHERE survey_use_id IS NOT NULL;",
    )?;
    Ok(())
}

/// Migration V59: per-entry variable-slot ingredient pins for crafting projects.
/// Keyword-slot recipes (e.g. brewing) have "variable" ingredient slots that the
/// generic material resolver fills from global preferences. To let a single
/// project entry represent one *specific* combination — such as a chosen Brewery
/// discovery combo — we store the concrete item IDs picked for those slots, in
/// slot order. Empty ('[]') means "resolve slots generically", preserving all
/// existing entries' behavior.
fn migration_v59_project_entry_slot_pins(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE crafting_project_entries ADD COLUMN slot_item_ids TEXT NOT NULL DEFAULT '[]';",
    )?;
    Ok(())
}

/// Migration V58: casino roulette spin outcomes (drives the Roulette dashboard
/// widget's outcome-percentage pie chart). Only the winning number is logged
/// (`[Status] Roulette ball ended on N!`); bets/payouts are never written to
/// disk, so we store outcomes only. Idempotent via the unique index — the same
/// spin re-ingested from chat backfill dedups on (spun_at, number).
fn migration_v58_roulette_results(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS roulette_results (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            spun_at TEXT NOT NULL,
            number INTEGER NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_roulette_dedup
            ON roulette_results(spun_at, number);",
    )?;
    Ok(())
}

/// Migration v57: fix the chat_messages FTS sync triggers.
///
/// `chat_messages_fts` is an **external-content** FTS5 table (`content=`). For
/// such tables a row must be removed with the special
/// `INSERT INTO ft(ft, rowid, …) VALUES('delete', …)` command, which supplies
/// the original column values so FTS5 knows which tokens to drop. The original
/// delete/update triggers (created with the table) used a plain
/// `DELETE FROM chat_messages_fts WHERE rowid = old.id`; in an AFTER DELETE
/// trigger the content row is already gone, so FTS5 can't read the old values
/// and the index/`_docsize` shadow table accumulate orphaned entries (and can
/// later report "database disk image is malformed").
///
/// This was latent because nothing deleted chat rows before — the new user-data
/// purge does, so the triggers must be correct first. We also run a one-time
/// `'rebuild'` to repair any drift already present.
fn migration_v57_fix_chat_fts_delete_triggers(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TRIGGER IF EXISTS chat_messages_fts_delete;
         DROP TRIGGER IF EXISTS chat_messages_fts_update;

         CREATE TRIGGER chat_messages_fts_delete AFTER DELETE ON chat_messages BEGIN
             INSERT INTO chat_messages_fts(chat_messages_fts, rowid, message, sender)
             VALUES('delete', old.id, old.message, old.sender);
         END;

         CREATE TRIGGER chat_messages_fts_update AFTER UPDATE ON chat_messages BEGIN
             INSERT INTO chat_messages_fts(chat_messages_fts, rowid, message, sender)
             VALUES('delete', old.id, old.message, old.sender);
             INSERT INTO chat_messages_fts(rowid, message, sender)
             VALUES (new.id, new.message, new.sender);
         END;

         -- Rebuild the index from the content table to clear any orphaned
         -- entries left by the previous (incorrect) delete idiom.
         INSERT INTO chat_messages_fts(chat_messages_fts) VALUES('rebuild');",
    )?;
    Ok(())
}

/// Migration v54: make kill/loot drop data zone-aware. Drop rates vary by zone
/// for the same monster name, so each kill records the area it happened in (the
/// internal area key, e.g. `AreaDesert2`, from `LOADING LEVEL` transitions) and
/// drop-rate stats are keyed by (enemy_name, zone). Imported aggregates carry the
/// zone too. Existing rows get NULL (= "unknown zone") since their zone wasn't
/// captured at the time; new kills and re-imports fill it in.
fn migration_v54_zone_aware_drops(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE enemy_kills ADD COLUMN zone TEXT;
         CREATE INDEX idx_enemy_kills_name_zone ON enemy_kills(enemy_name, zone);
         ALTER TABLE imported_enemy_kills_agg ADD COLUMN zone TEXT;
         ALTER TABLE imported_enemy_kill_loot_agg ADD COLUMN zone TEXT;",
    )?;
    Ok(())
}

/// Migration v55: make kill/loot drop data loadout-aware. Drop rates vary with the
/// player's equipped combat-skill pair (e.g. Sword/Shield vs Fire/Ice), so each
/// kill records the active loadout at the time — a normalized, order-independent
/// `skillA+skillB` key (from `ProcessSetActiveSkills` / `ProcessLoadAbilities`).
/// Drop-rate stats can then be segmented by (enemy_name, zone, combat_skills).
/// Imported aggregates carry it too. Existing rows and loadout-less imports get
/// NULL (= "unattributed"); new kills fill it in.
fn migration_v55_loadout_aware_drops(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE enemy_kills ADD COLUMN combat_skills TEXT;
         CREATE INDEX idx_enemy_kills_name_zone_skills
             ON enemy_kills(enemy_name, zone, combat_skills);
         ALTER TABLE imported_enemy_kills_agg ADD COLUMN combat_skills TEXT;
         ALTER TABLE imported_enemy_kill_loot_agg ADD COLUMN combat_skills TEXT;",
    )?;
    Ok(())
}

/// Migration v56: running estimate of the council wallet (internal `GOLD`),
/// per character+server. Anchored on the last character export
/// (`anchor_amount` at `anchor_at`); `delta_since` accumulates live wallet
/// gains/losses parsed from chat *after* the anchor. Estimate =
/// `anchor_amount + delta_since`. A fresh export re-anchors (resets
/// `delta_since` to 0). Income is captured well from the logs; most spends are
/// invisible, so the estimate drifts high until the next export re-anchors it.
fn migration_v56_currency_estimate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS currency_estimate (
            character_name TEXT NOT NULL,
            server_name    TEXT NOT NULL,
            currency_name  TEXT NOT NULL DEFAULT 'GOLD',
            anchor_amount  INTEGER NOT NULL DEFAULT 0,
            anchor_at      TEXT,
            delta_since    INTEGER NOT NULL DEFAULT 0,
            updated_at     TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (character_name, server_name, currency_name)
        );",
    )?;
    Ok(())
}

/// Migration V51: per-monster Combat Wisdom award history (drives the Combat
/// Wisdom dashboard widget — session earns + empirical per-monster cooldowns).
fn migration_v51_combat_wisdom_earns(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS combat_wisdom_earns (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            earned_at TEXT NOT NULL,
            amount INTEGER NOT NULL,
            source_name TEXT,
            verb TEXT NOT NULL,
            zone TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_cw_dedup
            ON combat_wisdom_earns(earned_at, source_name, amount);
        CREATE INDEX IF NOT EXISTS idx_cw_source
            ON combat_wisdom_earns(source_name, earned_at);",
    )?;
    Ok(())
}

/// Migration V52: vendor earnings tracking — add columns to track councils
/// earned from each vendor in the current period and lifetime.
fn migration_v52_vendor_earnings(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE game_state_npc_vendor ADD COLUMN councils_earned_current INTEGER DEFAULT 0;
         ALTER TABLE game_state_npc_vendor ADD COLUMN councils_earned_lifetime INTEGER DEFAULT 0;",
    )?;
    Ok(())
}

/// Migration v53: make imported drop-rate data permanent.
///
/// Originally the imported aggregate tables had a
/// `FOREIGN KEY (source_label) REFERENCES imported_kill_sources ON DELETE
/// CASCADE`, so removing an entry from the "Imported Sources" list also deleted
/// its contributed kill/loot data. The new behavior is that imported data merges
/// permanently into the player's database; "Remove" only drops the bookkeeping
/// entry from the sources list, leaving the merged data intact.
///
/// SQLite can't drop a foreign key in place, so rebuild both aggregate tables
/// without the FK (keeping `source_label` as a plain column — re-importing the
/// same file still replaces just that source's rows via the label). No other
/// table references these, so the rebuild is self-contained.
fn migration_v53_persist_imported_drop_data(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE imported_enemy_kills_agg_new (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_label TEXT NOT NULL,
            enemy_name TEXT NOT NULL,
            total_kills INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO imported_enemy_kills_agg_new (id, source_label, enemy_name, total_kills)
            SELECT id, source_label, enemy_name, total_kills FROM imported_enemy_kills_agg;
        DROP TABLE imported_enemy_kills_agg;
        ALTER TABLE imported_enemy_kills_agg_new RENAME TO imported_enemy_kills_agg;
        CREATE INDEX idx_imported_kills_source ON imported_enemy_kills_agg(source_label);
        CREATE INDEX idx_imported_kills_enemy ON imported_enemy_kills_agg(enemy_name);

        CREATE TABLE imported_enemy_kill_loot_agg_new (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_label TEXT NOT NULL,
            enemy_name TEXT NOT NULL,
            item_name TEXT NOT NULL,
            total_quantity INTEGER NOT NULL DEFAULT 0,
            times_dropped INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO imported_enemy_kill_loot_agg_new
            (id, source_label, enemy_name, item_name, total_quantity, times_dropped)
            SELECT id, source_label, enemy_name, item_name, total_quantity, times_dropped
            FROM imported_enemy_kill_loot_agg;
        DROP TABLE imported_enemy_kill_loot_agg;
        ALTER TABLE imported_enemy_kill_loot_agg_new RENAME TO imported_enemy_kill_loot_agg;
        CREATE INDEX idx_imported_loot_source ON imported_enemy_kill_loot_agg(source_label);
        CREATE INDEX idx_imported_loot_enemy ON imported_enemy_kill_loot_agg(enemy_name);
        CREATE INDEX idx_imported_loot_item ON imported_enemy_kill_loot_agg(item_name);",
    )?;
    Ok(())
}

/// Migration V21: CP-consuming recipes (shamanic infusion, crafting enhancements) for build planner.
fn migration_v21_build_preset_cp_recipes(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE build_preset_cp_recipes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            preset_id INTEGER NOT NULL REFERENCES build_presets(id) ON DELETE CASCADE,
            equip_slot TEXT NOT NULL,
            recipe_id INTEGER NOT NULL,
            recipe_name TEXT,
            cp_cost INTEGER NOT NULL,
            effect_type TEXT NOT NULL,
            effect_key TEXT NOT NULL,
            sort_order INTEGER DEFAULT 0
        );
        CREATE INDEX idx_build_preset_cp_recipes_preset ON build_preset_cp_recipes(preset_id);",
    )?;
    Ok(())
}

/// Migration V22: Resuscitation tracking — records who rezzed whom and when.
fn migration_v22_resuscitations(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE character_resuscitations (
            id INTEGER PRIMARY KEY,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            occurred_at TEXT NOT NULL,
            caster_name TEXT NOT NULL,
            target_name TEXT NOT NULL,
            success INTEGER NOT NULL DEFAULT 1,
            area TEXT
        );
        CREATE INDEX idx_resuscitations_character_server
            ON character_resuscitations(character_name, server_name);
        CREATE INDEX idx_resuscitations_occurred_at
            ON character_resuscitations(occurred_at);",
    )?;
    Ok(())
}

/// Migration V68: Other players' stall price observations — manual captures
/// and auto-detected purchases from browsing someone else's stall.
///
/// `price_unit = 0` is the "price unknown" sentinel (the game has no
/// zero-price listings; minimum is 1 council). The unique key drives
/// `INSERT OR IGNORE` idempotency: re-saving or re-detecting the same
/// (timestamp, item, stall, price) never duplicates. Purgeable via
/// `admin_commands::PURGE_TABLES` on the `observed_at` column.
fn migration_v68_stall_price_observations(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE stall_price_observations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            item_name TEXT NOT NULL,
            internal_name TEXT,
            item_type_id INTEGER,
            quantity INTEGER NOT NULL DEFAULT 1,
            price_unit INTEGER NOT NULL,
            stall_npc_entity_id INTEGER NOT NULL,
            stall_label TEXT NOT NULL,
            owner_name TEXT,
            source TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            notes TEXT,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(observed_at, item_name, stall_npc_entity_id, price_unit)
        );
        CREATE INDEX idx_spo_item ON stall_price_observations(item_type_id);
        CREATE INDEX idx_spo_observed ON stall_price_observations(observed_at DESC);
        CREATE INDEX idx_spo_stall ON stall_price_observations(stall_npc_entity_id);",
    )?;
    Ok(())
}

/// Migration V23: Stall Tracker — persisted PlayerShopLog book entries.
///
/// Every row is scoped to a specific `owner` (character) so multi-alt accounts
/// can't cross-contaminate. The unique key intentionally includes `entry_index`:
/// two buyers of the same item at the same price in the same minute would
/// otherwise collapse into one row since `event_timestamp` only has minute
/// precision. See docs/features/screens/economics/economics-stall-tracker.md.
fn migration_v23_stall_events(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE stall_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            event_timestamp TEXT NOT NULL,
            event_at TEXT,
            log_timestamp TEXT NOT NULL,
            log_title TEXT NOT NULL,
            action TEXT NOT NULL,
            player TEXT NOT NULL,
            owner TEXT,
            item TEXT,
            quantity INTEGER NOT NULL DEFAULT 1,
            price_unit REAL,
            price_total INTEGER,
            raw_message TEXT NOT NULL,
            entry_index INTEGER NOT NULL DEFAULT 0,
            ignored INTEGER NOT NULL DEFAULT 0,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(event_timestamp, raw_message, entry_index)
        );
        CREATE INDEX idx_stall_events_action          ON stall_events(action);
        CREATE INDEX idx_stall_events_created         ON stall_events(created_at DESC);
        CREATE INDEX idx_stall_events_timestamp       ON stall_events(event_timestamp);
        CREATE INDEX idx_stall_events_event_at        ON stall_events(event_at DESC);
        CREATE INDEX idx_stall_events_action_event_at ON stall_events(action, event_at DESC);
        CREATE INDEX idx_stall_events_player          ON stall_events(player);
        CREATE INDEX idx_stall_events_item            ON stall_events(item);
        CREATE INDEX idx_stall_events_owner           ON stall_events(owner);",
    )?;
    Ok(())
}

fn migration_v24_npc_vendor(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_state_npc_vendor (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            npc_key TEXT NOT NULL,
            vendor_gold_available INTEGER,
            vendor_gold_max INTEGER,
            vendor_gold_timer_start TEXT,
            last_interaction_at TEXT,
            last_sell_at TEXT,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name, npc_key)
        );
        CREATE INDEX IF NOT EXISTS idx_gs_npc_vendor_char ON game_state_npc_vendor(character_name, server_name);"
    )?;
    Ok(())
}

/// Migration V25: Item transaction provenance — attach source attribution to
/// every item gain recorded in `item_transactions`.
///
/// - `source_kind` — taxonomy string like `"mining"`, `"survey_map_use"`,
///   `"corpse_search"`, `"vendor_browsing"`, `"storage_browsing"`,
///   `"general_craft"`, `"survey_map_craft"`, `"uncertain"`, `"unknown"`,
///   `"not_applicable"`. Mirrors `ItemProvenance`/`ActivitySource` in the
///   Rust parser.
/// - `source_details` — JSON blob with source-kind-specific fields
///   (node_name, npc_name, recipe label, candidate list for uncertain, etc.).
/// - `confidence` — `"confident"`, `"probable"`, `"weak"`, or NULL when not
///   applicable.
///
/// All three columns are nullable so existing rows (pre-v25) read as NULL,
/// and so transactions inserted before provenance propagates through a
/// feature continue to work without code-churn.
fn migration_v25_item_transaction_provenance(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE item_transactions ADD COLUMN source_kind TEXT;
         ALTER TABLE item_transactions ADD COLUMN source_details TEXT;
         ALTER TABLE item_transactions ADD COLUMN confidence TEXT;
         CREATE INDEX IF NOT EXISTS idx_item_tx_source_kind
            ON item_transactions(source_kind);",
    )?;
    Ok(())
}

/// Migration V26: Survey tracker rewrite (Phase 5 of item-provenance overhaul).
///
/// Replaces the old `survey_session_stats` / `survey_events` / `survey_loot_items`
/// schema with a cleaner shape that integrates with the unified provenance
/// pipeline. Per-use loot is no longer denormalized into its own table — it's
/// queried from `item_transactions` filtered by `source_kind` and the
/// `source_details->>'survey_use_id'` JSON field added by the new aggregator.
///
/// See docs/plans/survey-tracker-rewrite.md for the full design.
///
/// **Destructive**: drops the old tables. Beta users may briefly lose
/// historical survey session data; this is acceptable per the user's framing.
fn migration_v26_survey_tracker_rewrite(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        -- NOTE: the old survey_session_stats / survey_events / survey_loot_items
        -- tables are intentionally NOT dropped in this migration. They stay in
        -- place alongside the new tables during the cutover so the legacy
        -- survey screen and its supporting Tauri commands keep working until
        -- the frontend rewrite lands. A follow-up migration (v27 most likely)
        -- will drop them once the new frontend is in place and validated.

        -- Per-session header. One session = one start→end span.
        CREATE TABLE survey_sessions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            -- 'manual' | 'crafting' | 'first_use'
            start_trigger TEXT NOT NULL,
            -- only set when start_trigger='crafting': how many maps were crafted
            -- in this session. Auto-end fires when consumed_count >= crafted_count
            -- AND no pending_loot uses remain.
            crafted_count INTEGER,
            consumed_count INTEGER NOT NULL DEFAULT 0,
            notes TEXT
        );
        CREATE INDEX idx_survey_sessions_char
            ON survey_sessions(character_name, server_name);
        -- Partial index for the common 'is there an active session?' query.
        CREATE INDEX idx_survey_sessions_active
            ON survey_sessions(character_name, server_name, ended_at)
            WHERE ended_at IS NULL;

        -- One row per survey-map use. Loot gains link back to this row via
        -- item_transactions.source_details->>'survey_use_id'.
        CREATE TABLE survey_uses (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER REFERENCES survey_sessions(id) ON DELETE SET NULL,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            used_at TEXT NOT NULL,
            map_internal_name TEXT NOT NULL,
            map_display_name TEXT NOT NULL,
            -- 'basic' | 'motherlode' | 'multihit'
            kind TEXT NOT NULL,
            -- live-tracked area where the use happened. Falls back to the area
            -- token parsed from map_internal_name if live area is unavailable.
            area TEXT,
            -- 'pending_loot' | 'completed' | 'aborted' | 'unknown'
            status TEXT NOT NULL DEFAULT 'pending_loot',
            -- denormalized convenience: total loot quantity attributed to this
            -- use. Updated as item_transactions are inserted; not the source
            -- of truth (item_transactions is).
            loot_qty INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX idx_survey_uses_session ON survey_uses(session_id);
        CREATE INDEX idx_survey_uses_char_used
            ON survey_uses(character_name, server_name, used_at);
        -- Partial index for the 'find pending uses to time-out' sweep.
        CREATE INDEX idx_survey_uses_pending
            ON survey_uses(status) WHERE status = 'pending_loot';

        -- Multihit nodes the player is actively mining. Persisted (not
        -- in-memory) so the 30-minute window survives app restart — losing
        -- this state would lose real loot attribution.
        CREATE TABLE open_multihit_nodes (
            node_entity_id INTEGER NOT NULL,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            survey_use_id INTEGER NOT NULL REFERENCES survey_uses(id) ON DELETE CASCADE,
            opened_at TEXT NOT NULL,
            last_hit_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name, node_entity_id)
        );
        CREATE INDEX idx_open_multihit_nodes_use
            ON open_multihit_nodes(survey_use_id);
        ",
    )?;
    Ok(())
}

/// Migration V27: Drop the legacy survey tables that v26 intentionally left
/// in place during cutover.
///
/// Order of operations across Phase 5:
///   v25 — added source_kind/source_details/confidence to item_transactions
///   v26 — created survey_sessions / survey_uses / open_multihit_nodes
///         (legacy tables intentionally kept alive so the legacy survey screen
///         could keep functioning)
///   v27 — drops the legacy tables now that the frontend's Historical and
///         Analytics tabs have been rewritten on the new ledger
///
/// The legacy schema served the old `SurveySessionTracker` and the History/
/// Analytics tabs that read from it. Both of those code paths are gone now.
/// Any historical session data written to the old tables is permanently lost
/// at this migration — beta users were warned (per the user's framing for
/// this overhaul).
fn migration_v27_drop_legacy_survey_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TABLE IF EXISTS survey_loot_items;
         DROP TABLE IF EXISTS survey_events;
         DROP TABLE IF EXISTS survey_session_stats;
         -- Survey-sharing tables (also no longer reachable; legacy import/
         -- export was tied to the old per-session schema).
         DROP TABLE IF EXISTS survey_imports;",
    )?;
    Ok(())
}

/// Backfill `survey_uses.area` for rows where it's NULL. Joins
/// `survey_types.zone` (populated at CDN-import time from the item's
/// Description field + the areas map). This catches all historical uses
/// recorded before the aggregator started pulling zone from survey_types.
fn migration_v28_backfill_survey_use_areas(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE survey_uses
            SET area = (
                SELECT st.zone
                  FROM survey_types st
                 WHERE st.internal_name = survey_uses.map_internal_name
            )
          WHERE area IS NULL",
        [],
    )?;
    Ok(())
}

/// Add session name, user-adjusted start/end overrides, and craft/loot
/// timing columns. All nullable so existing rows survive unchanged.
fn migration_v29_session_name_and_timestamps(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE survey_sessions ADD COLUMN name TEXT;
         ALTER TABLE survey_sessions ADD COLUMN user_started_at TEXT;
         ALTER TABLE survey_sessions ADD COLUMN user_ended_at TEXT;
         ALTER TABLE survey_sessions ADD COLUMN first_craft_at TEXT;
         ALTER TABLE survey_sessions ADD COLUMN last_craft_at TEXT;
         ALTER TABLE survey_sessions ADD COLUMN first_loot_at TEXT;
         ALTER TABLE survey_sessions ADD COLUMN last_loot_at TEXT;",
    )?;
    Ok(())
}

/// Normalize all survey_uses.area values to proper area keys from
/// survey_types.zone. This catches rows that were written before the CDN
/// ingestion started producing area keys, and rows that were written with
/// old-style zone strings like "Eltibule" instead of "AreaEltibule".
/// Runs once; the CDN-reload backfill in persist_cdn_data handles future cases.
fn migration_v30_normalize_survey_use_areas(conn: &Connection) -> Result<()> {
    // Overwrite ALL non-null area values with the survey_types.zone lookup,
    // not just NULLs — this catches "Eltibule" → "AreaEltibule" etc.
    conn.execute(
        "UPDATE survey_uses
            SET area = (
                SELECT st.zone
                  FROM survey_types st
                 WHERE st.internal_name = survey_uses.map_internal_name
                   AND st.zone IS NOT NULL
            )
          WHERE EXISTS (
                SELECT 1 FROM survey_types st
                 WHERE st.internal_name = survey_uses.map_internal_name
                   AND st.zone IS NOT NULL
                   AND st.zone != COALESCE(survey_uses.area, '')
          )",
        [],
    )?;
    Ok(())
}

/// Migration V5: Build planner tables for saving gear/mod builds per character.
fn migration_v5_build_planner(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE build_presets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_id TEXT NOT NULL,
            name TEXT NOT NULL,
            skill_primary TEXT,
            skill_secondary TEXT,
            target_level INTEGER DEFAULT 90,
            target_rarity TEXT DEFAULT 'Epic',
            notes TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE build_preset_mods (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            preset_id INTEGER NOT NULL REFERENCES build_presets(id) ON DELETE CASCADE,
            equip_slot TEXT NOT NULL,
            power_name TEXT NOT NULL,
            tier INTEGER,
            is_augment INTEGER DEFAULT 0,
            sort_order INTEGER DEFAULT 0
        );

        CREATE INDEX idx_build_presets_character ON build_presets(character_id);
        CREATE INDEX idx_build_preset_mods_preset ON build_preset_mods(preset_id);",
    )?;
    Ok(())
}

/// Migration V7: Ability bar planning for build presets.
/// Stores which abilities the user wants in each bar (primary, secondary, sidebar).
fn migration_v7_build_preset_abilities(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE build_preset_abilities (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            preset_id INTEGER NOT NULL REFERENCES build_presets(id) ON DELETE CASCADE,
            bar TEXT NOT NULL,
            slot_position INTEGER NOT NULL,
            ability_id INTEGER NOT NULL,
            ability_name TEXT
        );

        CREATE INDEX idx_build_preset_abilities_preset ON build_preset_abilities(preset_id);",
    )?;
    Ok(())
}

/// Migration V8: Add per-slot level, rarity, and crafting flags to slot items.
/// Items can now have individual level/rarity instead of using a single global value.
fn migration_v8_slot_item_level_rarity(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE build_preset_slot_items ADD COLUMN slot_level INTEGER NOT NULL DEFAULT 90;
         ALTER TABLE build_preset_slot_items ADD COLUMN slot_rarity TEXT NOT NULL DEFAULT 'Epic';
         ALTER TABLE build_preset_slot_items ADD COLUMN is_crafted INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE build_preset_slot_items ADD COLUMN is_masterwork INTEGER NOT NULL DEFAULT 0;",
    )?;
    Ok(())
}

/// Migration V9: Add per-slot skill overrides to build preset slot items.
/// Each slot can now independently choose which two skills its mods come from.
fn migration_v9_slot_per_slot_skills(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE build_preset_slot_items ADD COLUMN slot_skill_primary TEXT;
         ALTER TABLE build_preset_slot_items ADD COLUMN slot_skill_secondary TEXT;",
    )?;
    Ok(())
}

/// Migration V10: Add project grouping and per-entry stock targets for crafting projects.
/// group_name allows organizing projects under collapsible group headers.
/// target_stock enables "restock to X" mode where craft quantity auto-calculates from inventory.
fn migration_v10_crafting_groups_and_stock_targets(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE crafting_projects ADD COLUMN group_name TEXT DEFAULT NULL;
         ALTER TABLE crafting_project_entries ADD COLUMN target_stock INTEGER DEFAULT NULL;",
    )?;
    Ok(())
}

/// Migration V11: Character deaths tracking table.
/// Records each player death with the killer, ability, damage, and area context.
fn migration_v11_character_deaths(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE character_deaths (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            died_at TEXT NOT NULL,
            killer_name TEXT NOT NULL,
            killer_entity_id TEXT,
            killing_ability TEXT NOT NULL,
            health_damage INTEGER NOT NULL,
            armor_damage INTEGER NOT NULL DEFAULT 0,
            area TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX idx_deaths_char ON character_deaths(character_name, server_name);",
    )?;
    Ok(())
}

/// Migration V12: Track current area per character in game state.
fn migration_v12_game_state_area(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE game_state_area (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            area_name TEXT NOT NULL,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name)
        );",
    )?;
    Ok(())
}

/// Migration V13: Add damage_type column to character_deaths for CDN ability enrichment.
fn migration_v13_death_damage_type(conn: &Connection) -> Result<()> {
    conn.execute_batch("ALTER TABLE character_deaths ADD COLUMN damage_type TEXT DEFAULT NULL;")?;
    Ok(())
}

/// Migration V14: Damage sources leading up to each death.
fn migration_v14_death_damage_sources(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE death_damage_sources (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            death_id INTEGER NOT NULL REFERENCES character_deaths(id) ON DELETE CASCADE,
            event_order INTEGER NOT NULL,
            timestamp TEXT NOT NULL,
            attacker_name TEXT NOT NULL,
            attacker_entity_id TEXT,
            ability_name TEXT NOT NULL,
            health_damage INTEGER NOT NULL DEFAULT 0,
            armor_damage INTEGER NOT NULL DEFAULT 0,
            is_crit INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX idx_damage_sources_death ON death_damage_sources(death_id);",
    )?;
    Ok(())
}

/// Migration V15: Item transaction ledger — records every item gain/loss from both
/// Player.log and chat status for historical analysis and cross-source correlation.
fn migration_v15_item_transactions(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE item_transactions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp TEXT NOT NULL,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            item_name TEXT NOT NULL,
            internal_name TEXT,
            item_type_id INTEGER,
            quantity INTEGER NOT NULL,
            context TEXT NOT NULL,
            source TEXT NOT NULL,
            instance_id INTEGER,
            vault_key TEXT,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_item_tx_char ON item_transactions(character_name, server_name);
        CREATE INDEX idx_item_tx_item ON item_transactions(item_name);
        CREATE INDEX idx_item_tx_time ON item_transactions(timestamp);",
    )?;
    Ok(())
}

/// Migration V6: Base item selection per equipment slot in build planner.
/// Stores which item the user wants in each slot of a build preset.
fn migration_v6_build_preset_slot_items(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE build_preset_slot_items (
            preset_id INTEGER NOT NULL REFERENCES build_presets(id) ON DELETE CASCADE,
            equip_slot TEXT NOT NULL,
            item_id INTEGER NOT NULL,
            item_name TEXT,
            PRIMARY KEY (preset_id, equip_slot)
        );

        CREATE INDEX idx_build_preset_slot_items_preset ON build_preset_slot_items(preset_id);",
    )?;
    Ok(())
}

/// Migration V4: Remove the ON DELETE CASCADE foreign key from crafting_project_entries.recipe_id.
/// The recipes table is CDN data that gets wiped and reloaded on each CDN update.
/// The CASCADE FK caused all project entries to be deleted whenever CDN data refreshed.
/// We keep the project_id CASCADE (user-owned data) but drop the recipe_id FK entirely,
/// since recipe_name is already denormalized for display purposes.
fn migration_v4_fix_crafting_project_cascade(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE crafting_project_entries_new (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id INTEGER NOT NULL,
            recipe_id INTEGER NOT NULL,
            recipe_name TEXT NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            sort_order INTEGER NOT NULL DEFAULT 0,
            expanded_ingredient_ids TEXT NOT NULL DEFAULT '[]',
            FOREIGN KEY (project_id) REFERENCES crafting_projects(id) ON DELETE CASCADE
        );
        INSERT INTO crafting_project_entries_new
            SELECT * FROM crafting_project_entries;
        DROP TABLE crafting_project_entries;
        ALTER TABLE crafting_project_entries_new RENAME TO crafting_project_entries;
        CREATE INDEX idx_cpe_project ON crafting_project_entries(project_id);",
    )?;
    Ok(())
}

/// Migration V3: Fix skill level data after the incorrect v2 migration.
/// v2 set base_level = level - bonus_levels, but level was still the raw (base) value,
/// so base_level ended up as raw - bonus (wrong). Level was never updated to be the total.
/// Fix: set base_level = level (which is still raw/base), then level = base_level + bonus_levels.
fn migration_v3_fix_skill_levels(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "UPDATE game_state_skills SET base_level = level;
         UPDATE game_state_skills SET level = base_level + bonus_levels;",
    )?;
    Ok(())
}

/// Migration V2: Add base_level column to game_state_skills.
/// `level` stores the total (base + bonus) — what the game displays.
/// `base_level` stores level without bonuses — used for XP table indexing.
fn migration_v2_skill_base_level(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE game_state_skills ADD COLUMN base_level INTEGER NOT NULL DEFAULT 0;
         -- Existing `level` column stores the base (raw=). Copy it to base_level,
         -- then update level to be the total (base + bonus).
         UPDATE game_state_skills SET base_level = level;
         UPDATE game_state_skills SET level = level + bonus_levels;",
    )?;
    Ok(())
}

/// Migration V1: Complete unified schema with all tables
fn migration_v1_unified_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        -- ============================================================
        -- CDN DATA TABLES (game reference data)
        -- ============================================================

        -- CDN Version tracking
        CREATE TABLE cdn_version (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            version INTEGER NOT NULL,
            loaded_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );

        -- Items
        CREATE TABLE items (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT,
            icon_id INTEGER,
            value REAL,
            max_stack_size REAL,
            keywords TEXT,
            effect_descs TEXT,
            internal_name TEXT,
            food_desc TEXT,
            equip_slot TEXT,
            num_uses INTEGER,
            skill_reqs TEXT,
            behaviors TEXT,
            bestow_recipes TEXT,
            bestow_ability TEXT,
            bestow_quest TEXT,
            bestow_title INTEGER,
            craft_points INTEGER,
            crafting_target_level INTEGER,
            tsys_profile TEXT,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_items_name ON items(name COLLATE NOCASE);
        CREATE INDEX idx_items_icon ON items(icon_id);
        CREATE INDEX idx_items_equip_slot ON items(equip_slot);
        CREATE INDEX idx_items_food_desc ON items(food_desc);
        CREATE INDEX idx_items_tsys_profile ON items(tsys_profile);

        -- Skills
        CREATE TABLE skills (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            description TEXT,
            icon_id INTEGER,
            xp_table TEXT,
            keywords TEXT,
            combat BOOLEAN,
            max_bonus_levels INTEGER,
            parents TEXT,
            advancement_table TEXT,
            guest_level_cap INTEGER,
            hide_when_zero BOOLEAN,
            advancement_hints TEXT,
            rewards TEXT,
            reports TEXT,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_skills_name ON skills(name COLLATE NOCASE);

        -- Abilities
        CREATE TABLE abilities (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            internal_name TEXT,
            description TEXT,
            icon_id INTEGER,
            skill TEXT,
            level_req REAL,
            keywords TEXT,
            damage_type TEXT,
            reset_time REAL,
            target TEXT,
            prerequisite TEXT,
            upgrade_of TEXT,
            is_harmless BOOLEAN,
            animation TEXT,
            special_info TEXT,
            works_underwater BOOLEAN,
            works_while_falling BOOLEAN,
            pve TEXT,
            pvp TEXT,
            mana_cost INTEGER,
            power_cost INTEGER,
            armor_cost INTEGER,
            health_cost INTEGER,
            range REAL,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_abilities_name ON abilities(name COLLATE NOCASE);
        CREATE INDEX idx_abilities_skill ON abilities(skill);
        CREATE INDEX idx_abilities_damage_type ON abilities(damage_type);

        -- Recipes
        CREATE TABLE recipes (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            skill TEXT,
            skill_level_req REAL,
            icon_id INTEGER,
            num_result_items INTEGER,
            action_label TEXT,
            keywords TEXT,
            shares_name_with_item_id INTEGER,
            result_item_ids TEXT,
            ingredient_item_ids TEXT,
            result_effects TEXT,
            usage_delay REAL,
            reward_skill_xp_drop_off_level INTEGER,
            sort_skill TEXT,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_recipes_name ON recipes(name COLLATE NOCASE);
        CREATE INDEX idx_recipes_skill ON recipes(skill);
        CREATE INDEX idx_recipes_sort_skill ON recipes(sort_skill);

        -- Recipe Ingredients (normalized)
        CREATE TABLE recipe_ingredients (
            recipe_id INTEGER NOT NULL,
            item_id INTEGER,
            item_keys TEXT,
            description TEXT,
            stack_size INTEGER NOT NULL,
            chance_to_consume REAL,
            FOREIGN KEY (recipe_id) REFERENCES recipes(id) ON DELETE CASCADE,
            FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_recipe_ingredients_recipe ON recipe_ingredients(recipe_id);
        CREATE INDEX idx_recipe_ingredients_item ON recipe_ingredients(item_id);

        -- NPCs
        CREATE TABLE npcs (
            key TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            area_name TEXT,
            area_description TEXT,
            preferences TEXT,
            pos TEXT,
            services TEXT,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_npcs_name ON npcs(name COLLATE NOCASE);
        CREATE INDEX idx_npcs_area ON npcs(area_name);

        -- NPC Skills (many-to-many)
        CREATE TABLE npc_skills (
            npc_key TEXT NOT NULL,
            skill TEXT NOT NULL,
            PRIMARY KEY (npc_key, skill),
            FOREIGN KEY (npc_key) REFERENCES npcs(key) ON DELETE CASCADE
        );
        CREATE INDEX idx_npc_skills_skill ON npc_skills(skill);

        -- Quests
        CREATE TABLE quests (
            internal_name TEXT PRIMARY KEY,
            raw_data TEXT NOT NULL
        );

        -- XP Tables
        CREATE TABLE xp_tables (
            id INTEGER PRIMARY KEY,
            internal_name TEXT,
            xp_amounts TEXT,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_xp_tables_name ON xp_tables(internal_name);

        -- TSys Client Info (crafting system definitions)
        CREATE TABLE tsys_client_info (
            key TEXT PRIMARY KEY,
            internal_name TEXT,
            skill TEXT,
            slots TEXT,
            prefix TEXT,
            suffix TEXT,
            tiers TEXT,
            is_unavailable BOOLEAN,
            is_hidden_from_transmutation BOOLEAN,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_tsys_client_info_skill ON tsys_client_info(skill);

        -- Item Uses (recipe cross-reference)
        CREATE TABLE item_uses (
            key TEXT PRIMARY KEY,
            recipes_that_use_item TEXT,
            raw_json TEXT NOT NULL
        );

        -- Areas
        CREATE TABLE areas (
            key TEXT PRIMARY KEY,
            friendly_name TEXT,
            short_friendly_name TEXT,
            raw_json TEXT NOT NULL
        );
        CREATE INDEX idx_areas_friendly_name ON areas(friendly_name);

        -- ============================================================
        -- PLAYER DATA TABLES (user-generated data)
        -- ============================================================

        -- User Characters
        CREATE TABLE user_characters (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            source TEXT NOT NULL CHECK (source IN ('report', 'manual', 'login')),
            is_active BOOLEAN NOT NULL DEFAULT 0,
            latest_report_time TIMESTAMP,
            last_login_time TIMESTAMP,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(character_name, server_name)
        );
        CREATE INDEX idx_user_characters_active ON user_characters(is_active);

        -- Vendor Prices
        CREATE TABLE vendor_prices (
            npc_key TEXT NOT NULL,
            item_id INTEGER NOT NULL,
            sell_price REAL NOT NULL,
            currency TEXT DEFAULT 'Councils',
            updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY (npc_key, item_id, currency),
            FOREIGN KEY (npc_key) REFERENCES npcs(key) ON DELETE CASCADE,
            FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_vendor_prices_item ON vendor_prices(item_id);
        CREATE INDEX idx_vendor_prices_npc ON vendor_prices(npc_key);

        -- Market Prices
        CREATE TABLE market_prices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            item_id INTEGER NOT NULL,
            price REAL NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            vendor_type TEXT CHECK (vendor_type IN ('bazaar', 'player_vendor', 'work_order')),
            vendor_name TEXT,
            observed_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            notes TEXT,
            FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_market_prices_item ON market_prices(item_id);
        CREATE INDEX idx_market_prices_observed ON market_prices(observed_at DESC);
        CREATE INDEX idx_market_prices_vendor_type ON market_prices(vendor_type);

        -- Market Values (user-specified player-to-player prices)
        CREATE TABLE market_values (
            server_name TEXT NOT NULL,
            item_type_id INTEGER NOT NULL,
            item_name TEXT NOT NULL,
            market_value INTEGER NOT NULL,
            notes TEXT,
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (server_name, item_type_id)
        );
        CREATE INDEX idx_market_values_item ON market_values(item_type_id);
        CREATE INDEX idx_market_values_name ON market_values(item_name);

        -- Sales History
        CREATE TABLE sales_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            item_id INTEGER NOT NULL,
            quantity INTEGER NOT NULL,
            sale_price REAL NOT NULL,
            sale_method TEXT CHECK (sale_method IN ('vendor', 'bazaar', 'trade', 'consignment')),
            buyer_name TEXT,
            sold_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            notes TEXT,
            FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_sales_history_item ON sales_history(item_id);
        CREATE INDEX idx_sales_history_sold_at ON sales_history(sold_at DESC);

        -- Event Log
        CREATE TABLE event_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            event_type TEXT NOT NULL,
            event_data TEXT NOT NULL,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_event_log_type ON event_log(event_type);
        CREATE INDEX idx_event_log_created ON event_log(created_at DESC);

        -- ============================================================
        -- SURVEY DATA TABLES
        -- ============================================================

        -- Pre-parsed survey types (derived from items + recipes during CDN ingestion)
        CREATE TABLE survey_types (
            item_id          INTEGER PRIMARY KEY,
            internal_name    TEXT NOT NULL,
            name             TEXT NOT NULL,
            zone             TEXT,
            icon_id          INTEGER,
            survey_category  TEXT NOT NULL,
            is_motherlode    BOOLEAN NOT NULL DEFAULT 0,
            skill_req_name   TEXT,
            skill_req_level  INTEGER,
            survey_skill_req INTEGER,
            recipe_id        INTEGER,
            survey_xp        REAL,
            survey_xp_first_time REAL,
            crafting_cost    REAL
        );
        CREATE INDEX idx_survey_types_zone ON survey_types(zone);
        CREATE INDEX idx_survey_types_category ON survey_types(survey_category);
        CREATE INDEX idx_survey_types_name ON survey_types(name COLLATE NOCASE);

        -- Survey Session Stats - pre-computed aggregate summary for historical browsing
        CREATE TABLE survey_session_stats (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL DEFAULT 'Survey Session',
            notes TEXT NOT NULL DEFAULT '',
            start_time TIMESTAMP NOT NULL,
            end_time TIMESTAMP,
            maps_started INTEGER NOT NULL DEFAULT 0,
            surveys_located INTEGER NOT NULL DEFAULT 0,
            surveys_completed INTEGER NOT NULL DEFAULT 0,
            surveying_xp_gained INTEGER NOT NULL DEFAULT 0,
            mining_xp_gained INTEGER NOT NULL DEFAULT 0,
            geology_xp_gained INTEGER NOT NULL DEFAULT 0,
            total_revenue INTEGER NOT NULL DEFAULT 0,
            total_cost INTEGER NOT NULL DEFAULT 0,
            total_profit INTEGER NOT NULL DEFAULT 0,
            profit_per_hour INTEGER NOT NULL DEFAULT 0,
            elapsed_seconds INTEGER NOT NULL DEFAULT 0,
            is_manual BOOLEAN DEFAULT 0,
            speed_bonus_count INTEGER NOT NULL DEFAULT 0,
            survey_types_used TEXT,
            maps_used_summary TEXT,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_survey_session_stats_start ON survey_session_stats(start_time DESC);
        CREATE INDEX idx_survey_session_stats_created ON survey_session_stats(created_at DESC);

        -- Survey Events - detailed logging of individual survey events
        CREATE TABLE survey_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp TIMESTAMP NOT NULL,
            session_id INTEGER,
            event_type TEXT NOT NULL CHECK (event_type IN ('session_start', 'completed', 'map_crafted', 'survey_used', 'motherlode_completed')),
            map_type TEXT,
            survey_type TEXT,
            speed_bonus_earned BOOLEAN DEFAULT 0,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (session_id) REFERENCES survey_session_stats(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_survey_events_timestamp ON survey_events(timestamp DESC);
        CREATE INDEX idx_survey_events_session ON survey_events(session_id);
        CREATE INDEX idx_survey_events_type ON survey_events(event_type);

        -- Survey Loot Items - individual items obtained from surveys
        CREATE TABLE survey_loot_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            event_id INTEGER NOT NULL,
            item_id INTEGER,
            item_name TEXT NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            is_speed_bonus BOOLEAN NOT NULL DEFAULT 0,
            is_primary BOOLEAN NOT NULL DEFAULT 0,
            obtained_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (event_id) REFERENCES survey_events(id) ON DELETE CASCADE,
            FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE SET NULL
        );
        CREATE INDEX idx_survey_loot_items_event ON survey_loot_items(event_id);
        CREATE INDEX idx_survey_loot_items_item ON survey_loot_items(item_id);
        CREATE INDEX idx_survey_loot_items_name ON survey_loot_items(item_name);
        CREATE INDEX idx_survey_loot_items_speed_bonus ON survey_loot_items(is_speed_bonus);
        CREATE INDEX idx_survey_loot_items_obtained ON survey_loot_items(obtained_at DESC);

        -- ============================================================
        -- CHAT DATA TABLES
        -- ============================================================

        -- Chat Messages with deduplication constraint
        CREATE TABLE chat_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp TIMESTAMP NOT NULL,
            channel TEXT,
            sender TEXT,
            message TEXT NOT NULL,
            is_system BOOLEAN NOT NULL DEFAULT 0,
            log_file TEXT NOT NULL,
            from_player BOOLEAN DEFAULT NULL,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_chat_messages_timestamp ON chat_messages(timestamp DESC);
        CREATE INDEX idx_chat_messages_channel ON chat_messages(channel);
        CREATE INDEX idx_chat_messages_sender ON chat_messages(sender);
        CREATE INDEX idx_chat_messages_log_file ON chat_messages(log_file);
        CREATE INDEX idx_chat_messages_created ON chat_messages(created_at DESC);

        -- Unique constraint to prevent duplicate messages
        CREATE UNIQUE INDEX idx_chat_messages_unique
        ON chat_messages(timestamp, channel, sender, message);

        -- Full-text search index for message content
        CREATE VIRTUAL TABLE chat_messages_fts USING fts5(
            message,
            sender,
            content=chat_messages,
            content_rowid=id
        );

        -- Triggers to keep FTS index in sync
        CREATE TRIGGER chat_messages_fts_insert AFTER INSERT ON chat_messages BEGIN
            INSERT INTO chat_messages_fts(rowid, message, sender)
            VALUES (new.id, new.message, new.sender);
        END;

        CREATE TRIGGER chat_messages_fts_delete AFTER DELETE ON chat_messages BEGIN
            DELETE FROM chat_messages_fts WHERE rowid = old.id;
        END;

        CREATE TRIGGER chat_messages_fts_update AFTER UPDATE ON chat_messages BEGIN
            DELETE FROM chat_messages_fts WHERE rowid = old.id;
            INSERT INTO chat_messages_fts(rowid, message, sender)
            VALUES (new.id, new.message, new.sender);
        END;

        -- Chat Item Links - items referenced in chat messages
        CREATE TABLE chat_item_links (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            message_id INTEGER NOT NULL,
            raw_text TEXT NOT NULL,
            item_name TEXT NOT NULL,
            skill TEXT,
            item_id INTEGER,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (message_id) REFERENCES chat_messages(id) ON DELETE CASCADE,
            FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE SET NULL
        );
        CREATE INDEX idx_chat_item_links_message ON chat_item_links(message_id);
        CREATE INDEX idx_chat_item_links_item ON chat_item_links(item_id);
        CREATE INDEX idx_chat_item_links_item_name ON chat_item_links(item_name);
        CREATE INDEX idx_chat_item_links_skill ON chat_item_links(skill);

        -- Chat log file tracking (legacy - will be replaced by log_file_positions)
        CREATE TABLE chat_log_files (
            file_path TEXT PRIMARY KEY,
            file_name TEXT NOT NULL,
            file_date TEXT NOT NULL,
            last_position INTEGER NOT NULL DEFAULT 0,
            last_processed TIMESTAMP,
            player_name TEXT,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_chat_log_files_date ON chat_log_files(file_date DESC);

        -- ============================================================
        -- LOG FILE POSITION TRACKING (unified for all log types)
        -- ============================================================

        CREATE TABLE log_file_positions (
            file_path TEXT PRIMARY KEY,
            file_type TEXT NOT NULL CHECK (file_type IN ('chat', 'player')),
            last_position INTEGER NOT NULL DEFAULT 0,
            last_modified TIMESTAMP,
            last_processed TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            player_name TEXT,
            metadata TEXT
        );
        CREATE INDEX idx_log_positions_type ON log_file_positions(file_type);
        CREATE INDEX idx_log_positions_processed ON log_file_positions(last_processed DESC);

        -- ============================================================
        -- CHARACTER SNAPSHOT TABLES (from /outputcharacter and /outputitems)
        -- ============================================================

        -- Character snapshots (from /outputcharacter)
        CREATE TABLE character_snapshots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            snapshot_timestamp TIMESTAMP NOT NULL,
            race TEXT,
            import_date TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            raw_json TEXT NOT NULL,
            UNIQUE(character_name, server_name, snapshot_timestamp)
        );
        CREATE INDEX idx_snapshots_char ON character_snapshots(character_name, snapshot_timestamp DESC);
        CREATE INDEX idx_snapshots_import ON character_snapshots(import_date DESC);

        -- Skill levels per snapshot
        CREATE TABLE character_skill_levels (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            skill_name TEXT NOT NULL,
            level INTEGER NOT NULL,
            bonus_levels INTEGER NOT NULL DEFAULT 0,
            xp_toward_next INTEGER NOT NULL DEFAULT 0,
            xp_needed_for_next INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_skill_levels_snapshot ON character_skill_levels(snapshot_id);
        CREATE INDEX idx_skill_levels_skill ON character_skill_levels(skill_name, snapshot_id);

        -- NPC favor levels per snapshot
        CREATE TABLE character_npc_favor (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            npc_key TEXT NOT NULL,
            favor_level TEXT NOT NULL,
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_npc_favor_snapshot ON character_npc_favor(snapshot_id);
        CREATE INDEX idx_npc_favor_npc ON character_npc_favor(npc_key, snapshot_id);

        -- Item snapshots (from /outputitems)
        CREATE TABLE character_item_snapshots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            snapshot_timestamp TIMESTAMP NOT NULL,
            import_date TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            raw_json TEXT NOT NULL,
            UNIQUE(character_name, server_name, snapshot_timestamp)
        );
        CREATE INDEX idx_item_snapshots_char ON character_item_snapshots(character_name, snapshot_timestamp DESC);
        CREATE INDEX idx_item_snapshots_import ON character_item_snapshots(import_date DESC);

        -- Individual items in snapshots
        CREATE TABLE character_snapshot_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            item_snapshot_id INTEGER NOT NULL,
            type_id INTEGER NOT NULL,
            storage_vault TEXT NOT NULL DEFAULT '',
            is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
            stack_size INTEGER NOT NULL,
            value INTEGER,
            item_name TEXT NOT NULL,
            slot TEXT,
            level INTEGER,
            is_crafted BOOLEAN NOT NULL DEFAULT 0,
            crafter TEXT,
            durability REAL,
            craft_points INTEGER,
            uses_remaining INTEGER,
            transmute_count INTEGER,
            attuned_to TEXT,
            tsys_powers TEXT,
            tsys_imbue_power TEXT,
            tsys_imbue_power_tier INTEGER,
            pet_husbandry_state TEXT,
            FOREIGN KEY (item_snapshot_id) REFERENCES character_item_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_snapshot_items_snapshot ON character_snapshot_items(item_snapshot_id);
        CREATE INDEX idx_snapshot_items_vault ON character_snapshot_items(storage_vault);
        CREATE INDEX idx_snapshot_items_type ON character_snapshot_items(type_id);

        -- Recipe completions per snapshot
        CREATE TABLE character_recipe_completions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            recipe_key TEXT NOT NULL,
            completions INTEGER NOT NULL,
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_recipe_completions_snapshot ON character_recipe_completions(snapshot_id);
        CREATE INDEX idx_recipe_completions_key ON character_recipe_completions(recipe_key, snapshot_id);

        -- Character stats per snapshot
        CREATE TABLE character_stats (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            stat_key TEXT NOT NULL,
            value REAL NOT NULL,
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_character_stats_snapshot ON character_stats(snapshot_id);
        CREATE INDEX idx_character_stats_key ON character_stats(stat_key, snapshot_id);

        -- Character currencies per snapshot
        CREATE TABLE character_currencies (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            currency_key TEXT NOT NULL,
            amount INTEGER NOT NULL,
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_character_currencies_snapshot ON character_currencies(snapshot_id);
        CREATE INDEX idx_character_currencies_key ON character_currencies(currency_key, snapshot_id);

        -- Active quests per snapshot (from /outputcharacter ActiveQuests + ActiveWorkOrders + CompletedWorkOrders + CompletedQuests)
        -- category is one of: 'active', 'work_order', 'completed_work_order', 'completed'
        CREATE TABLE character_active_quests (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            snapshot_id INTEGER NOT NULL,
            quest_key TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT 'active',
            FOREIGN KEY (snapshot_id) REFERENCES character_snapshots(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_active_quests_snapshot ON character_active_quests(snapshot_id);
        CREATE INDEX idx_active_quests_key ON character_active_quests(quest_key, snapshot_id);

        -- ============================================================
        -- GOURMAND TRACKER TABLES
        -- ============================================================

        -- Pre-parsed food items (derived from items table during CDN ingestion)
        CREATE TABLE foods (
            item_id     INTEGER PRIMARY KEY,
            name        TEXT NOT NULL,
            icon_id     INTEGER,
            food_category TEXT NOT NULL,
            food_level  INTEGER NOT NULL,
            gourmand_req INTEGER,
            effect_descs TEXT NOT NULL,
            keywords    TEXT NOT NULL,
            value       REAL
        );
        CREATE INDEX idx_foods_category ON foods(food_category);
        CREATE INDEX idx_foods_level ON foods(food_level);
        CREATE INDEX idx_foods_name ON foods(name COLLATE NOCASE);

        -- Last-known gourmand report (single snapshot, overwritten on each import)
        CREATE TABLE gourmand_eaten_foods (
            food_name   TEXT PRIMARY KEY,
            times_eaten INTEGER NOT NULL,
            imported_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        -- ============================================================
        -- FARMING CALCULATOR TABLES
        -- ============================================================

        -- Farming session summary
        CREATE TABLE farming_sessions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL DEFAULT 'Farming Session',
            notes TEXT NOT NULL DEFAULT '',
            start_time TEXT NOT NULL,
            end_time TEXT,
            elapsed_seconds INTEGER NOT NULL DEFAULT 0,
            total_paused_seconds INTEGER NOT NULL DEFAULT 0,
            vendor_gold INTEGER NOT NULL DEFAULT 0,
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_farming_sessions_created ON farming_sessions(created_at DESC);

        -- XP gains per skill per session
        CREATE TABLE farming_session_skills (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL,
            skill_id INTEGER NOT NULL,
            skill_name TEXT NOT NULL,
            xp_gained INTEGER NOT NULL DEFAULT 0,
            levels_gained INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (session_id) REFERENCES farming_sessions(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_farming_skills_session ON farming_session_skills(session_id);

        -- Net item changes per session
        CREATE TABLE farming_session_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL,
            item_name TEXT NOT NULL,
            net_quantity INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (session_id) REFERENCES farming_sessions(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_farming_items_session ON farming_session_items(session_id);

        -- Favor changes per session
        CREATE TABLE farming_session_favors (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL,
            npc_key TEXT NOT NULL,
            npc_name TEXT NOT NULL,
            delta REAL NOT NULL DEFAULT 0,
            FOREIGN KEY (session_id) REFERENCES farming_sessions(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_farming_favors_session ON farming_session_favors(session_id);

        -- ============================================================
        -- CRAFTING HELPER TABLES
        -- ============================================================

        -- Saved crafting projects
        CREATE TABLE crafting_projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            notes TEXT NOT NULL DEFAULT '',
            created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_crafting_projects_updated ON crafting_projects(updated_at DESC);

        -- Recipes within a project
        CREATE TABLE crafting_project_entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id INTEGER NOT NULL,
            recipe_id INTEGER NOT NULL,
            recipe_name TEXT NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            sort_order INTEGER NOT NULL DEFAULT 0,
            expanded_ingredient_ids TEXT NOT NULL DEFAULT '[]',
            FOREIGN KEY (project_id) REFERENCES crafting_projects(id) ON DELETE CASCADE,
            FOREIGN KEY (recipe_id) REFERENCES recipes(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_cpe_project ON crafting_project_entries(project_id);

        -- ============================================================
        -- GAME STATE TABLES (last-known-value, per character+server)
        -- ============================================================

        -- Known servers
        CREATE TABLE servers (
            server_name TEXT PRIMARY KEY,
            display_name TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        -- Session singleton: tracks active character and last login
        CREATE TABLE game_state_session (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            last_login_at TEXT,
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        -- Skills: one row per skill per character+server
        CREATE TABLE game_state_skills (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            skill_id INTEGER NOT NULL,
            skill_name TEXT NOT NULL,
            level INTEGER NOT NULL,
            bonus_levels INTEGER NOT NULL DEFAULT 0,
            xp INTEGER NOT NULL DEFAULT 0,
            tnl INTEGER NOT NULL DEFAULT 0,
            max_level INTEGER NOT NULL DEFAULT 0,
            last_confirmed_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'log',
            PRIMARY KEY (character_name, server_name, skill_id)
        );
        CREATE INDEX idx_gs_skills_char ON game_state_skills(character_name, server_name);

        -- Active combat skills: single row per character+server
        CREATE TABLE game_state_active_skills (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            skill1_id INTEGER NOT NULL,
            skill1_name TEXT NOT NULL,
            skill2_id INTEGER NOT NULL,
            skill2_name TEXT NOT NULL,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name)
        );

        -- Attributes: one row per attribute per character+server
        CREATE TABLE game_state_attributes (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            attribute_name TEXT NOT NULL,
            value REAL NOT NULL,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name, attribute_name)
        );
        CREATE INDEX idx_gs_attributes_char ON game_state_attributes(character_name, server_name);

        -- Weather: singleton (world state, not per-character)
        CREATE TABLE game_state_weather (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            weather_name TEXT NOT NULL,
            is_active INTEGER NOT NULL DEFAULT 1,
            last_confirmed_at TEXT NOT NULL
        );

        -- Combat state: single row per character+server
        CREATE TABLE game_state_combat (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            in_combat INTEGER NOT NULL DEFAULT 0,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name)
        );

        -- Mount state: single row per character+server
        CREATE TABLE game_state_mount (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            is_mounted INTEGER NOT NULL DEFAULT 0,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name)
        );

        -- Inventory: one row per item instance per character+server
        CREATE TABLE game_state_inventory (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            instance_id INTEGER NOT NULL,
            item_name TEXT NOT NULL,
            item_type_id INTEGER,
            stack_size INTEGER NOT NULL DEFAULT 1,
            slot_index INTEGER NOT NULL DEFAULT -1,
            last_confirmed_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'log',
            PRIMARY KEY (character_name, server_name, instance_id)
        );
        CREATE INDEX idx_gs_inventory_char ON game_state_inventory(character_name, server_name);
        CREATE INDEX idx_gs_inventory_item ON game_state_inventory(item_name);

        -- Recipes: one row per recipe per character+server (completion count)
        CREATE TABLE game_state_recipes (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            recipe_id INTEGER NOT NULL,
            completion_count INTEGER NOT NULL DEFAULT 0,
            last_confirmed_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'log',
            PRIMARY KEY (character_name, server_name, recipe_id)
        );
        CREATE INDEX idx_gs_recipes_char ON game_state_recipes(character_name, server_name);

        -- Equipment: one row per slot per character+server
        CREATE TABLE game_state_equipment (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            slot TEXT NOT NULL,
            appearance_key TEXT NOT NULL,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name, slot)
        );
        CREATE INDEX idx_gs_equipment_char ON game_state_equipment(character_name, server_name);

        -- NPC Favor: per-line deltas in favor_events (session sums by query) + tier from snapshots
        CREATE TABLE game_state_favor (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            npc_key TEXT NOT NULL,
            npc_name TEXT NOT NULL,
            cumulative_delta REAL NOT NULL DEFAULT 0,
            favor_tier TEXT,
            last_confirmed_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'log',
            PRIMARY KEY (character_name, server_name, npc_key)
        );
        CREATE INDEX idx_gs_favor_char ON game_state_favor(character_name, server_name);

        -- Currencies: snapshot-only currencies (Gold, Councils, etc.)
        CREATE TABLE game_state_currencies (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            currency_name TEXT NOT NULL,
            amount REAL NOT NULL DEFAULT 0,
            last_confirmed_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'snapshot',
            PRIMARY KEY (character_name, server_name, currency_name)
        );
        CREATE INDEX idx_gs_currencies_char ON game_state_currencies(character_name, server_name);

        -- Active effects/buffs
        CREATE TABLE game_state_effects (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            effect_instance_id INTEGER NOT NULL,
            effect_name TEXT,
            source_entity_id INTEGER NOT NULL DEFAULT 0,
            last_confirmed_at TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name, effect_instance_id)
        );
        CREATE INDEX idx_gs_effects_char ON game_state_effects(character_name, server_name);

        -- Storage vault contents: one row per item per vault per character
        CREATE TABLE game_state_storage (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            vault_key TEXT NOT NULL,
            instance_id INTEGER NOT NULL,
            item_name TEXT NOT NULL,
            item_type_id INTEGER,
            stack_size INTEGER NOT NULL DEFAULT 1,
            slot_index INTEGER NOT NULL DEFAULT -1,
            last_confirmed_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'log',
            PRIMARY KEY (character_name, server_name, vault_key, instance_id)
        );
        CREATE INDEX idx_gs_storage_char ON game_state_storage(character_name, server_name);
        CREATE INDEX idx_gs_storage_vault ON game_state_storage(vault_key);

        -- Tracked skills: player-curated list of skills to watch closely
        CREATE TABLE tracked_skills (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            skill_name TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (character_name, server_name, skill_name)
        );
        "
    )?;

    Ok(())
}

/// Migration V17: Gift log — tracks individual gift events for weekly gift-limit tracking.
fn migration_v17_gift_log(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE game_state_gift_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            npc_key TEXT NOT NULL,
            npc_name TEXT NOT NULL,
            gifted_at TEXT NOT NULL,
            favor_delta REAL NOT NULL
        );
        CREATE INDEX idx_gs_gift_log_char ON game_state_gift_log(character_name, server_name);
        CREATE INDEX idx_gs_gift_log_npc_week ON game_state_gift_log(character_name, server_name, npc_key, gifted_at);
        "
    )?;

    Ok(())
}

/// Migration V18: Fix all timestamps that were stored with incorrect timezone handling.
///
/// Two bugs existed:
///
/// 1) Player.log timestamps are UTC but were treated as local time. The old code did:
///    stored = actual_utc - tz_offset_seconds
///    For UTC-7 (offset=-25200): stored = utc + 25200 (7 hours too late).
///    Fix: correct = stored + offset  (player_modifier)
///
/// 2) Chat.log timestamps are local time but were stored as-is (treated as UTC).
///    For UTC-7 (offset=-25200): stored = local = utc + (-offset) = utc - 25200
fn migration_v18_fix_timestamps(conn: &Connection, tz_offset_seconds: Option<i32>) -> Result<bool> {
    let offset = match tz_offset_seconds {
        Some(o) if o != 0 => o,
        _ => {
            // No offset known or offset is zero — nothing to fix; defer
            // record_migration(18) so the fix still runs once a real offset
            // is available (caller records only when this returns true).
            return Ok(false);
        }
    };

    // SQLite datetime() accepts a modifier like '+3600 seconds' or '-3600 seconds'
    let player_modifier = format!("{} seconds", offset);
    let chat_modifier = format!("{} seconds", -offset);

    // --- Player.log-derived timestamps (need +offset correction) ---

    // Tables with last_confirmed_at columns
    let last_confirmed_tables = [
        "game_state_skills",
        "game_state_active_skills",
        "game_state_attributes",
        "game_state_weather",
        "game_state_combat",
        "game_state_mount",
        "game_state_inventory",
        "game_state_equipment",
        "game_state_effects",
        "game_state_storage",
        "game_state_recipes",
        "game_state_favor",
    ];

    for table in &last_confirmed_tables {
        conn.execute(
            &format!(
                "UPDATE {} SET last_confirmed_at = datetime(last_confirmed_at, ?1)
                 WHERE last_confirmed_at IS NOT NULL",
                table
            ),
            [&player_modifier],
        )?;
    }

    // game_state_gift_log: gifted_at column
    conn.execute(
        "UPDATE game_state_gift_log SET gifted_at = datetime(gifted_at, ?1)
         WHERE gifted_at IS NOT NULL",
        [&player_modifier],
    )?;

    // item_transactions: Player.log-sourced rows
    conn.execute(
        "UPDATE item_transactions SET timestamp = datetime(timestamp, ?1)
         WHERE timestamp IS NOT NULL AND source != 'chat_status'",
        [&player_modifier],
    )?;

    // survey_session_stats: start_time and end_time
    conn.execute(
        "UPDATE survey_session_stats SET
            start_time = datetime(start_time, ?1),
            end_time = CASE WHEN end_time IS NOT NULL THEN datetime(end_time, ?1) ELSE NULL END
         WHERE start_time IS NOT NULL",
        [&player_modifier],
    )?;

    // survey_events: timestamp
    conn.execute(
        "UPDATE survey_events SET timestamp = datetime(timestamp, ?1)
         WHERE timestamp IS NOT NULL",
        [&player_modifier],
    )?;

    // --- Chat.log-derived timestamps (need -offset correction) ---

    // chat_messages: timestamp column
    conn.execute(
        "UPDATE chat_messages SET timestamp = datetime(timestamp, ?1)
         WHERE timestamp IS NOT NULL",
        [&chat_modifier],
    )?;

    // item_transactions: chat_status-sourced rows
    conn.execute(
        "UPDATE item_transactions SET timestamp = datetime(timestamp, ?1)
         WHERE timestamp IS NOT NULL AND source = 'chat_status'",
        [&chat_modifier],
    )?;

    // character_deaths: died_at (from chat combat events)
    conn.execute(
        "UPDATE character_deaths SET died_at = datetime(died_at, ?1)
         WHERE died_at IS NOT NULL",
        [&chat_modifier],
    )?;

    // death_damage_sources: timestamp (from chat combat events)
    conn.execute(
        "UPDATE death_damage_sources SET timestamp = datetime(timestamp, ?1)
         WHERE timestamp IS NOT NULL",
        [&chat_modifier],
    )?;

    eprintln!(
        "[migration_v18] Fixed timestamps: Player.log correction={}, Chat.log correction={}",
        player_modifier, chat_modifier
    );

    Ok(true)
}

/// Migration V19: Price Helper — persistent crafting price quotes.
fn migration_v19_price_helper(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE price_helper_quotes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            notes TEXT NOT NULL DEFAULT '',
            fee_config TEXT NOT NULL DEFAULT '{\"per_craft_fee\":0,\"material_pct\":0,\"material_pct_basis\":\"total\",\"flat_fee\":0}',
            customer_provides TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE price_helper_entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            quote_id INTEGER NOT NULL REFERENCES price_helper_quotes(id) ON DELETE CASCADE,
            recipe_id INTEGER NOT NULL,
            recipe_name TEXT NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            sort_order INTEGER NOT NULL DEFAULT 0
        );

        CREATE INDEX idx_price_helper_entries_quote ON price_helper_entries(quote_id);
        "
    )?;

    Ok(())
}

/// Migration V20: Add pricing fields to crafting projects (integrated price helper).
fn migration_v20_project_pricing(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE crafting_projects ADD COLUMN fee_config TEXT NOT NULL DEFAULT '{\"per_craft_fee\":0,\"material_pct\":0,\"material_pct_basis\":\"total\",\"flat_fee\":0}';
         ALTER TABLE crafting_projects ADD COLUMN customer_provides TEXT NOT NULL DEFAULT '{}';"
    )?;

    Ok(())
}

/// Migration V16: Survey data sharing — import tracking table + import_id on sessions.
fn migration_v16_survey_data_imports(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE survey_data_imports (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            label TEXT NOT NULL,
            source_player TEXT,
            session_count INTEGER NOT NULL DEFAULT 0,
            event_count INTEGER NOT NULL DEFAULT 0,
            imported_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
        );

        ALTER TABLE survey_session_stats ADD COLUMN import_id INTEGER
            REFERENCES survey_data_imports(id) ON DELETE CASCADE;

        CREATE INDEX idx_survey_session_stats_import ON survey_session_stats(import_id);
        ",
    )?;

    Ok(())
}

/// Migration V31: Recreate abilities table with the full current schema.
/// The V1 schema was edited after some databases were created, so older databases
/// may be missing columns (internal_name, upgrade_of, etc.). Since abilities is
/// pure CDN data (repopulated on every CDN load), DROP + CREATE is safe and
/// guarantees all columns exist.
fn migration_v31_abilities_internal_name(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TABLE IF EXISTS abilities;
         CREATE TABLE abilities (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             internal_name TEXT,
             description TEXT,
             icon_id INTEGER,
             skill TEXT,
             level_req REAL,
             keywords TEXT,
             damage_type TEXT,
             reset_time REAL,
             target TEXT,
             prerequisite TEXT,
             upgrade_of TEXT,
             is_harmless BOOLEAN,
             animation TEXT,
             special_info TEXT,
             works_underwater BOOLEAN,
             works_while_falling BOOLEAN,
             pve TEXT,
             pvp TEXT,
             mana_cost INTEGER,
             power_cost INTEGER,
             armor_cost INTEGER,
             health_cost INTEGER,
             range REAL,
             raw_json TEXT NOT NULL
         );
         CREATE INDEX idx_abilities_name ON abilities(name COLLATE NOCASE);
         CREATE INDEX idx_abilities_skill ON abilities(skill);
         CREATE INDEX idx_abilities_damage_type ON abilities(damage_type);",
    )?;

    Ok(())
}

/// Migration V33: New game state tables for moon phase, guild, directed goals, and player strings.
fn migration_v33_new_game_state_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_state_moon (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             phase TEXT NOT NULL,
             last_confirmed_at TEXT NOT NULL
         );

         CREATE TABLE IF NOT EXISTS game_state_guild (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             guild_id INTEGER NOT NULL,
             guild_name TEXT NOT NULL,
             motd TEXT NOT NULL DEFAULT '',
             last_confirmed_at TEXT NOT NULL,
             PRIMARY KEY (character_name, server_name)
         );

         CREATE TABLE IF NOT EXISTS game_state_directed_goals (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             goal_id INTEGER NOT NULL,
             last_confirmed_at TEXT NOT NULL,
             PRIMARY KEY (character_name, server_name, goal_id)
         );

         CREATE TABLE IF NOT EXISTS game_state_strings (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             key TEXT NOT NULL,
             value TEXT NOT NULL,
             last_confirmed_at TEXT NOT NULL,
             PRIMARY KEY (character_name, server_name, key)
         );

         CREATE TABLE IF NOT EXISTS game_state_books (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             book_type TEXT NOT NULL,
             title TEXT NOT NULL,
             content TEXT NOT NULL,
             captured_at TEXT NOT NULL,
             UNIQUE(character_name, server_name, book_type, title)
         );",
    )?;
    Ok(())
}

/// Migration V34: Milking cooldown timers and character report stats.
fn migration_v34_milking_and_stats(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS milking_timers (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             cow_name TEXT NOT NULL,
             zone TEXT NOT NULL,
             last_milked_at TEXT NOT NULL,
             PRIMARY KEY (character_name, server_name, cow_name, zone)
         );

         CREATE TABLE IF NOT EXISTS character_report_stats (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             category TEXT NOT NULL,
             stat_name TEXT NOT NULL,
             stat_value TEXT NOT NULL,
             updated_at TEXT NOT NULL,
             PRIMARY KEY (character_name, server_name, category, stat_name)
         );",
    )?;
    Ok(())
}

/// Migration V36: Player-to-player milking log for leaderboards.
fn migration_v36_player_milking_log(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_milking_log (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             other_player TEXT NOT NULL,
             direction TEXT NOT NULL CHECK (direction IN ('milked', 'milked_by')),
             milked_at TEXT NOT NULL
         );
         CREATE INDEX idx_player_milking_char ON player_milking_log(character_name, server_name);
         CREATE INDEX idx_player_milking_other ON player_milking_log(character_name, server_name, other_player, direction);",
    )?;
    Ok(())
}

/// Migration V35: Add min/max tracking columns to game_state_attributes.
fn migration_v35_attribute_extremes(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE game_state_attributes ADD COLUMN min_value REAL;
         ALTER TABLE game_state_attributes ADD COLUMN max_value REAL;
         -- Seed min/max from current values for existing rows
         UPDATE game_state_attributes SET min_value = value, max_value = value
            WHERE min_value IS NULL;",
    )?;
    Ok(())
}

/// Migration V37: Words of Power — tracks discovered words for the dashboard widget.
fn migration_v37_words_of_power(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE words_of_power (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            word TEXT NOT NULL,
            power_name TEXT NOT NULL,
            description TEXT,
            discovered_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'auto',
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX idx_words_of_power_char_server ON words_of_power(character_name, server_name);",
    )?;
    Ok(())
}

fn migration_v32_brewing_discoveries(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS brewing_discoveries (
             id INTEGER PRIMARY KEY,
             character TEXT NOT NULL,
             recipe_id INTEGER NOT NULL,
             ingredient_ids TEXT NOT NULL,
             power TEXT NOT NULL,
             power_tier INTEGER NOT NULL,
             effect_label TEXT,
             race_restriction TEXT,
             item_name TEXT,
             first_seen_at TEXT NOT NULL,
             last_seen_at TEXT NOT NULL,
             UNIQUE(character, recipe_id, ingredient_ids)
         );
         CREATE INDEX IF NOT EXISTS idx_brewing_disc_char ON brewing_discoveries(character);
         CREATE INDEX IF NOT EXISTS idx_brewing_disc_recipe ON brewing_discoveries(recipe_id);",
    )?;

    Ok(())
}

/// Migration V38: Allow 'self_milked' direction in player_milking_log.
/// SQLite doesn't support ALTER CHECK constraints, so we recreate the table.
fn migration_v38_self_milking(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE player_milking_log_new (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             other_player TEXT NOT NULL,
             direction TEXT NOT NULL CHECK (direction IN ('milked', 'milked_by', 'self_milked')),
             milked_at TEXT NOT NULL
         );
         INSERT INTO player_milking_log_new SELECT * FROM player_milking_log;
         DROP TABLE player_milking_log;
         ALTER TABLE player_milking_log_new RENAME TO player_milking_log;
         CREATE INDEX idx_player_milking_char ON player_milking_log(character_name, server_name);
         CREATE INDEX idx_player_milking_other ON player_milking_log(character_name, server_name, other_player, direction);",
    )?;
    Ok(())
}

/// Migration V39: Teleportation bind locations parsed from SkillReport books.
/// Stores primary/secondary bind pad locations and mushroom circle attunements.
/// Migration V40: User timers — general-purpose countdown timers persisted per character.
/// Supports both manual timers (user-created) and auto-detected timers from game events.
fn migration_v40_user_timers(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE user_timers (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            label TEXT NOT NULL,
            duration_seconds INTEGER NOT NULL,
            started_at TEXT NOT NULL,
            paused_at TEXT,
            area_key TEXT,
            source TEXT NOT NULL DEFAULT 'manual'
        );
        CREATE INDEX idx_user_timers_char_server ON user_timers(character_name, server_name);",
    )?;
    Ok(())
}

fn migration_v41_garden_almanac(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS garden_almanac (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            crop_name TEXT NOT NULL,
            zone_name TEXT NOT NULL,
            event_start TEXT,
            event_end TEXT,
            is_current INTEGER NOT NULL DEFAULT 0,
            captured_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_garden_almanac_char_server
            ON garden_almanac(character_name, server_name);

        CREATE TABLE IF NOT EXISTS garden_almanac_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            crop_name TEXT NOT NULL,
            zone_name TEXT NOT NULL,
            event_start TEXT,
            event_end TEXT,
            captured_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_garden_almanac_history_char_server
            ON garden_almanac_history(character_name, server_name);
        CREATE INDEX IF NOT EXISTS idx_garden_almanac_history_crop
            ON garden_almanac_history(crop_name, zone_name);",
    )?;
    Ok(())
}

fn migration_v39_teleportation_binds(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_state_teleportation (
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            primary_bind TEXT,
            secondary_bind TEXT,
            mushroom_circle_1 TEXT,
            mushroom_circle_2 TEXT,
            last_updated TEXT NOT NULL,
            PRIMARY KEY (character_name, server_name)
        );",
    )?;
    Ok(())
}

/// Migration V42: Player messages — tracks pigeon and stall-note messages.
fn migration_v42_player_messages(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            timestamp TEXT NOT NULL,
            message_type TEXT NOT NULL,
            direction TEXT NOT NULL,
            other_player TEXT NOT NULL,
            body TEXT NOT NULL DEFAULT '',
            item_name TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_player_messages_char_server
            ON player_messages(character_name, server_name, timestamp DESC);",
    )?;
    Ok(())
}

/// Migration V43: Hoplology studies tracking table.
fn migration_v43_hoplology_studies(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS hoplology_studies (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            item_name TEXT NOT NULL,
            studied_at TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'auto',
            UNIQUE(character_name, server_name, item_name)
        );
        CREATE INDEX IF NOT EXISTS idx_hoplology_char_server
            ON hoplology_studies(character_name, server_name, studied_at DESC);",
    )?;
    Ok(())
}

/// Migration V44: Rebuild hoplology_studies to guarantee UNIQUE constraint
/// and clean up duplicate/stale rows from early development.
/// Migration v45: Kill tracking system.
/// - `enemy_kills` — every enemy kill observed from chat combat FATALITY lines
/// - `enemy_kill_loot` — items looted from a specific killed enemy (linked via entity_id matching)
/// - `farming_session_kills` — aggregated kill counts per enemy type per farming session
fn migration_v45_kill_tracking(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE enemy_kills (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            enemy_name TEXT NOT NULL,
            enemy_entity_id TEXT NOT NULL,
            killing_ability TEXT NOT NULL,
            health_damage INTEGER NOT NULL DEFAULT 0,
            armor_damage INTEGER NOT NULL DEFAULT 0,
            killed_at TEXT NOT NULL,
            character_name TEXT,
            server_name TEXT,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_enemy_kills_name ON enemy_kills(enemy_name);
        CREATE INDEX idx_enemy_kills_entity ON enemy_kills(enemy_entity_id);

        CREATE TABLE enemy_kill_loot (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kill_id INTEGER NOT NULL,
            item_name TEXT NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            FOREIGN KEY (kill_id) REFERENCES enemy_kills(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_kill_loot_kill ON enemy_kill_loot(kill_id);

        CREATE TABLE farming_session_kills (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL,
            enemy_name TEXT NOT NULL,
            kill_count INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (session_id) REFERENCES farming_sessions(id) ON DELETE CASCADE
        );
        CREATE INDEX idx_farming_kills_session ON farming_session_kills(session_id);",
    )?;
    Ok(())
}

fn migration_v44_hoplology_dedup(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "-- Rebuild table: keep best row per (character, server, item).
         -- Prefer source='chat' over 'report'/'auto'; among ties keep newest studied_at.
         CREATE TABLE hoplology_studies_new (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             item_name TEXT NOT NULL,
             studied_at TEXT NOT NULL,
             source TEXT NOT NULL DEFAULT 'auto',
             UNIQUE(character_name, server_name, item_name)
         );
         INSERT INTO hoplology_studies_new (character_name, server_name, item_name, studied_at, source)
             SELECT character_name, server_name, item_name, studied_at, source
             FROM (
                 SELECT character_name, server_name, item_name, studied_at, source,
                        ROW_NUMBER() OVER (
                            PARTITION BY character_name, server_name, item_name
                            ORDER BY CASE source WHEN 'chat' THEN 0 WHEN 'auto' THEN 1 ELSE 2 END,
                                     studied_at DESC
                        ) AS rn
                 FROM hoplology_studies
             )
             WHERE rn = 1;
         DROP TABLE hoplology_studies;
         ALTER TABLE hoplology_studies_new RENAME TO hoplology_studies;
         CREATE INDEX IF NOT EXISTS idx_hoplology_char_server
             ON hoplology_studies(character_name, server_name, studied_at DESC);"
    )?;
    Ok(())
}

/// Migration V46: Add `manually_marked` column to `gourmand_eaten_foods`.
///
/// This column was added to the v1 schema definition (for fresh installs) but
/// no incremental migration was created, so existing databases from before that
/// edit are missing it. All existing rows get `manually_marked = 0` (imported
/// from report, not manually toggled).
fn migration_v46_gourmand_manually_marked(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE gourmand_eaten_foods ADD COLUMN manually_marked INTEGER NOT NULL DEFAULT 0;",
    )?;
    Ok(())
}

/// Migration v47: Imported kill/loot drop-rate data, for the community
/// database sharing feature. Stored separately from the player's own
/// `enemy_kills`/`enemy_kill_loot` (ground truth) so "mine" / "imported" /
/// "combined" views can be computed without ever mutating personal data.
/// Each import is tagged with a `source_label` (the imported file's name);
/// re-importing the same label replaces just that source's rows, so repeat
/// imports of the same file never double-count.
fn migration_v47_imported_kill_loot_data(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE imported_kill_sources (
            source_label TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            imported_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );

        CREATE TABLE imported_enemy_kills_agg (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_label TEXT NOT NULL,
            enemy_name TEXT NOT NULL,
            total_kills INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (source_label) REFERENCES imported_kill_sources(source_label) ON DELETE CASCADE
        );
        CREATE INDEX idx_imported_kills_source ON imported_enemy_kills_agg(source_label);
        CREATE INDEX idx_imported_kills_enemy ON imported_enemy_kills_agg(enemy_name);

        CREATE TABLE imported_enemy_kill_loot_agg (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_label TEXT NOT NULL,
            enemy_name TEXT NOT NULL,
            item_name TEXT NOT NULL,
            total_quantity INTEGER NOT NULL DEFAULT 0,
            times_dropped INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (source_label) REFERENCES imported_kill_sources(source_label) ON DELETE CASCADE
        );
        CREATE INDEX idx_imported_loot_source ON imported_enemy_kill_loot_agg(source_label);
        CREATE INDEX idx_imported_loot_enemy ON imported_enemy_kill_loot_agg(enemy_name);
        CREATE INDEX idx_imported_loot_item ON imported_enemy_kill_loot_agg(item_name);"
    )?;
    Ok(())
}

/// Migration v48: Deduplication support for the kill/loot database, enabling
/// historical backfill (e.g. ingesting Player-prev.log on rotation) to coexist
/// with live tailing without double-counting.
///
/// - A UNIQUE index on the natural key of a kill lets both the live tailer and
///   the historical ingester use `INSERT OR IGNORE` — the same real kill
///   (identical character/server/entity/timestamp from the same Chat.log
///   FATALITY line) is written at most once regardless of source.
/// - `player_prev_ingests` records the content hash of each backed-up log so a
///   given rotation is never re-processed.
///
/// De-dupes any pre-existing duplicate kill rows first so the UNIQUE index can
/// be created (live tailing shouldn't produce exact dups, but be safe).
fn migration_v48_kill_dedup_and_ingest_tracking(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM enemy_kills
         WHERE id NOT IN (
             SELECT MIN(id) FROM enemy_kills
             GROUP BY character_name, server_name, enemy_entity_id, killed_at
         );

         CREATE UNIQUE INDEX idx_enemy_kills_dedup
             ON enemy_kills(character_name, server_name, enemy_entity_id, killed_at);

         CREATE TABLE player_prev_ingests (
             content_hash TEXT PRIMARY KEY,
             source_path TEXT,
             ingested_at DATETIME DEFAULT CURRENT_TIMESTAMP,
             kills_added INTEGER NOT NULL DEFAULT 0,
             loot_added INTEGER NOT NULL DEFAULT 0
         );",
    )?;
    Ok(())
}

/// Migration v49: pivot the drop-rate model from chat-FATALITY kills to
/// Player.log corpse searches.
///
/// The old model attributed loot by matching a chat-FATALITY kill's entity_id
/// against the Player.log corpse entity_id; those IDs don't match, so loot was
/// almost never attributed and the DB sat near-empty. The new model records one
/// kill row per *lootable* searched corpse (Player.log `Search Corpse of X`)
/// keyed by the corpse entity_id, which matches the loot's corpse entity_id —
/// so attribution is reliable.
///
/// - Wipes the old (near-empty, mis-attributed) `enemy_kills`/`enemy_kill_loot`
///   rows and the `player_prev_ingests` log so backfills re-run under the new
///   model.
/// - Adds `enemy_kill_loot.instance_id` (the item's signed-32-bit instance id,
///   stored bit-preserved as INTEGER) and a UNIQUE index on
///   `(kill_id, instance_id)`. Each looted item instance is unique, so two
///   separate single-stacks of the same item off one corpse stay as two rows —
///   `INSERT OR IGNORE` only collapses a genuine re-read of the same instance.
fn migration_v49_corpse_search_loot_model(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM enemy_kill_loot;
         DELETE FROM enemy_kills;
         DELETE FROM player_prev_ingests;

         ALTER TABLE enemy_kill_loot ADD COLUMN instance_id INTEGER;

         CREATE UNIQUE INDEX idx_kill_loot_dedup
             ON enemy_kill_loot(kill_id, instance_id);",
    )?;
    Ok(())
}

/// Migration v50: per-extract butchering/skinning detail.
///
/// Records one row per skinning/butchering yield with the conditions at harvest
/// time — the player's Butchering/Skinning level, the equipment skill bonus, and
/// the anatomy family + level for that monster type — all parsed from Player.log
/// (`ProcessUpdateSkill` + the corpse body's "(with a +N skill bonus from
/// equipment)"). Surfaced in the farming item hover tooltips. Separate from the
/// loot-drop tables since extracts produce no `ProcessRemoveLoot`.
fn migration_v50_corpse_extracts(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE corpse_extracts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            character_name TEXT,
            server_name TEXT,
            corpse_name TEXT,
            item_name TEXT NOT NULL,
            quantity INTEGER NOT NULL DEFAULT 1,
            skill TEXT NOT NULL,
            skill_level INTEGER,
            equipment_bonus INTEGER,
            anatomy_family TEXT,
            anatomy_level INTEGER,
            extracted_at TEXT,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX idx_corpse_extracts_item ON corpse_extracts(item_name);
        CREATE INDEX idx_corpse_extracts_corpse ON corpse_extracts(corpse_name);",
    )?;
    Ok(())
}

/// Migration V63: make a cow's milking timer identity per-cow, not per-cow-per-zone.
///
/// A cow's 1-hour milk cooldown is a property of the NPC itself — the game's
/// cooldown message ("You've already milked Homer in the past hour.") carries no
/// zone. The original schema keyed `milking_timers` on
/// `(character, server, cow_name, zone)`, so the *same* cow recorded once with a
/// known area and once while `current_area` was still unknown (zone = '') landed
/// in two rows. The widget then showed that cow twice — a live countdown under
/// its real zone plus a phantom "Ready!" (or vice-versa) under a blank zone.
///
/// Drop `zone` from the primary key so each cow occupies a single row. Existing
/// duplicates are merged: keep the most recent `last_milked_at`, and adopt the
/// most recent *non-empty* zone as the grouping label (falling back to '' only
/// when every recorded row had an unknown area). The write path (see
/// `record_cow_milk` / `record_cow_milk_backfill`) is updated to conflict on the
/// new key and to never overwrite a good zone with a blank one.
fn migration_v63_milking_timers_per_cow(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE milking_timers_new (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             cow_name TEXT NOT NULL,
             zone TEXT NOT NULL,
             last_milked_at TEXT NOT NULL,
             PRIMARY KEY (character_name, server_name, cow_name)
         );

         INSERT INTO milking_timers_new
             (character_name, server_name, cow_name, zone, last_milked_at)
         SELECT m.character_name, m.server_name, m.cow_name,
                COALESCE(
                    (SELECT z.zone FROM milking_timers z
                      WHERE z.character_name = m.character_name
                        AND z.server_name = m.server_name
                        AND z.cow_name = m.cow_name
                        AND z.zone != ''
                      ORDER BY z.last_milked_at DESC
                      LIMIT 1),
                    ''
                ) AS zone,
                MAX(m.last_milked_at) AS last_milked_at
         FROM milking_timers m
         GROUP BY m.character_name, m.server_name, m.cow_name;

         DROP TABLE milking_timers;
         ALTER TABLE milking_timers_new RENAME TO milking_timers;",
    )?;
    Ok(())
}

/// Migration V107: byte cursors for the idempotent startup backfills.
fn migration_v107_backfill_cursors(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS backfill_cursors (
            backfill TEXT NOT NULL,
            file_path TEXT NOT NULL,
            last_position INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (backfill, file_path)
         );",
    )
}

/// Migration V108: remember the user's confirmed build-planner gear per slot.
/// The report cannot mark worn items, so store the choice once and stop asking
/// for the same slot on later opens.
fn migration_v108_remembered_build_gear(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS build_remembered_gear (
            character_id TEXT NOT NULL,
            equip_slot TEXT NOT NULL,
            item_id INTEGER NOT NULL,
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (character_id, equip_slot)
         );",
    )
}

/// Migration V109: per-character "kept on purpose" recipe item ids.
/// Stored in SQLite (like build_remembered_gear) so the existing rename/delete
/// lifecycle carries them with the character identity. Dev profiles are
/// disposable: there is no migration from retired view-preference keys. No
/// second index is needed — the (character_name, server_name, item_id) PK
/// already indexes the prefix.
fn migration_v109_hidden_recipe_items(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS recipe_items_hidden (
             character_name TEXT NOT NULL,
             server_name TEXT NOT NULL,
             item_id INTEGER NOT NULL,
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             PRIMARY KEY (character_name, server_name, item_id)
         );",
    )
}

/// Migration V110: disambiguate remembered gear by item identity + mod signature.
/// A type id alone is not unique among owned copies, which left slots like Main
/// Hand and Ring empty. This migration carries an empty-fingerprint default;
/// v111 clears pre-existing rows and rejects empty fingerprints, so no legacy
/// empty-fingerprint fallback matching survives.
fn migration_v110_remembered_gear_fingerprint(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE build_remembered_gear
            ADD COLUMN fingerprint TEXT NOT NULL DEFAULT '';",
    )
}

/// Migration V111: reset remembered gear to the current schema, clear
/// pre-existing rows, and canonicalize every legacy planner key.
///
/// Remembered gear is a per-character convenience cache, not user-authored
/// data. Rows written before v110 carry an empty fingerprint, and rows written
/// before rarity inference was fixed can carry stale old-Epic fingerprints;
/// neither is compatible with the current candidate rarity/fingerprint identity.
/// Instead of carrying compatibility matching, drop every existing row once so
/// the user reconfirms the loadout and the next remember writes a current
/// fingerprint. Rebuilding also removes v110's temporary empty-string default,
/// rejects empty fingerprints at the schema boundary, and adds the user's
/// confirmed `augment_power` override (NULL = infer from report; the report
/// has no explicit augment position because a post-augment transmute can leave
/// a regular mod after the augment in `TSysPowers`).
///
/// The same upgrade also normalizes every distinct raw `build_presets` /
/// `build_remembered_gear` key to the canonical resolved character identity,
/// including legacy whitespace-padded server scopes. Names with no real server
/// (or ambiguous multiple user-character servers with no snapshot to
/// disambiguate) keep the deterministic `Name@Unknown` fallback as their
/// canonical scope rather than an alias of a known real server. Presets all
/// follow in place; remembered gear was just cleared, while the shared
/// normalizer still resolves any rows present in minimal/partial fixtures.
fn migration_v111_remembered_gear_cache_reset(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE build_remembered_gear_v111 (
            character_id TEXT NOT NULL,
            equip_slot TEXT NOT NULL,
            item_id INTEGER NOT NULL,
            fingerprint TEXT NOT NULL CHECK (fingerprint <> ''),
            augment_power TEXT,
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (character_id, equip_slot)
         );
         DROP TABLE build_remembered_gear;
         ALTER TABLE build_remembered_gear_v111 RENAME TO build_remembered_gear;",
    )?;
    normalize_planner_character_identity(conn)
}

/// Whether a table exists (migration-local mirror of the test helper).
fn mig_table_exists(conn: &Connection, table: &str) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table],
        |r| r.get(0),
    )
}

/// Normalize legacy whitespace-padded identity rows (TODO 54): v111
/// canonicalized planner keys but left `user_characters` /
/// `character_item_snapshots` untouched, and resolvers compare trimmed
/// names — padded duplicates of one identity could coexist forever.
/// Groups by trimmed identity (Rust Unicode trim, matching new writes):
/// the already-clean row keeps the key (else the first row, trimmed in
/// place); `user_characters` extras merge `source` (report-sticky),
/// `is_active` (OR) and login/report times (max) into it, then delete.
/// Snapshot extras at the same timestamp are the same report slot: the
/// losing row deletes, but its `character_snapshot_items` merge onto the
/// kept row (reassigned `item_snapshot_id`, ids preserved — the items
/// table's only identity is its `id` PK). Items that exactly duplicate
/// (all payload columns, multiset) an item already on the kept row are
/// absorbed instead of reassigned, so the dominant same-report collision
/// does not double-count; divergent items survive. Tables absent in
/// minimal fixtures are skipped.
fn normalize_padded_identity_rows(conn: &Connection) -> Result<()> {
    if mig_table_exists(conn, "user_characters")? {
        #[derive(Clone)]
        struct UserRow {
            id: i64,
            name: String,
            server: String,
            source: String,
            is_active: i64,
            latest: Option<String>,
            login: Option<String>,
            updated: Option<String>,
        }
        // Legacy fixtures may carry a minimal user_characters (no id /
        // meta columns): key by rowid and merge meta only when present.
        let mut col_stmt =
            conn.prepare("SELECT name FROM pragma_table_xinfo('user_characters')")?;
        let cols: std::collections::HashSet<String> = col_stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<_, _>>()?;
        drop(col_stmt);
        let has_meta = cols.contains("is_active")
            && cols.contains("latest_report_time")
            && cols.contains("last_login_time")
            && cols.contains("updated_at");
        let rows: Vec<UserRow> = if has_meta {
            let mut stmt = conn.prepare(
                "SELECT rowid, character_name, server_name, source, is_active,
                        latest_report_time, last_login_time, updated_at
                 FROM user_characters ORDER BY rowid",
            )?;
            let rows: Vec<UserRow> = stmt
                .query_map([], |r| {
                    Ok(UserRow {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        server: r.get(2)?,
                        source: r.get(3)?,
                        is_active: r.get(4)?,
                        latest: r.get(5)?,
                        login: r.get(6)?,
                        updated: r.get(7)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        } else {
            let mut stmt = conn.prepare(
                "SELECT rowid, character_name, server_name, source
                 FROM user_characters ORDER BY rowid",
            )?;
            stmt.query_map([], |r| {
                Ok(UserRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    server: r.get(2)?,
                    source: r.get(3)?,
                    is_active: 0,
                    latest: None,
                    login: None,
                    updated: None,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut groups: std::collections::BTreeMap<(String, String), Vec<UserRow>> =
            std::collections::BTreeMap::new();
        for row in rows {
            groups
                .entry((row.name.trim().to_string(), row.server.trim().to_string()))
                .or_default()
                .push(row);
        }
        for ((name, server), group) in &groups {
            // Placeholder identities delete outright (v82 purge shape,
            // extended to tab/newline-only names via the trimmed key):
            // a whitespace-only or ??? name trimmed-to-blank must not
            // survive as a canonical blank row.
            if name.is_empty() || name == "???" {
                for row in group {
                    conn.execute("DELETE FROM user_characters WHERE rowid = ?1", [row.id])?;
                }
                continue;
            }
            let clean = group
                .iter()
                .position(|r| &r.name == name && &r.server == server);
            let canon = &group[clean.unwrap_or(0)];
            if group.len() == 1 && clean.is_some() {
                continue;
            }
            let source = if group.iter().any(|r| r.source == "report") {
                "report".to_string()
            } else {
                canon.source.clone()
            };
            let is_active = if group.iter().any(|r| r.is_active != 0) {
                1
            } else {
                0
            };
            let latest = group.iter().filter_map(|r| r.latest.clone()).max();
            let login = group.iter().filter_map(|r| r.login.clone()).max();
            // updated_at is an ordering key (picker/session resolution):
            // merge the max so a deleted extra's newer stamp is not lost.
            let updated = group.iter().filter_map(|r| r.updated.clone()).max();
            if has_meta {
                conn.execute(
                    "UPDATE user_characters
                     SET character_name = ?1, server_name = ?2, source = ?3,
                         is_active = ?4, latest_report_time = ?5, last_login_time = ?6,
                         updated_at = ?7
                     WHERE rowid = ?8",
                    rusqlite::params![
                        name, server, source, is_active, latest, login, updated, canon.id
                    ],
                )?;
            } else {
                conn.execute(
                    "UPDATE user_characters
                     SET character_name = ?1, server_name = ?2, source = ?3
                     WHERE rowid = ?4",
                    rusqlite::params![name, server, source, canon.id],
                )?;
            }
            for row in group {
                if row.id != canon.id {
                    conn.execute("DELETE FROM user_characters WHERE rowid = ?1", [row.id])?;
                }
            }
        }
    }
    if mig_table_exists(conn, "character_item_snapshots")? {
        let mut stmt = conn.prepare(
            "SELECT rowid, character_name, server_name, CAST(snapshot_timestamp AS TEXT)
             FROM character_item_snapshots ORDER BY rowid",
        )?;
        let rows: Vec<(i64, String, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        drop(stmt);
        let has_items = mig_table_exists(conn, "character_snapshot_items")?;
        type SnapshotRow = (i64, String, String);
        let mut groups: std::collections::BTreeMap<(String, String, String), Vec<SnapshotRow>> =
            std::collections::BTreeMap::new();
        for (id, name, server, ts) in rows {
            groups
                .entry((name.trim().to_string(), server.trim().to_string(), ts))
                .or_default()
                .push((id, name, server));
        }
        for ((name, server, _ts), group) in &groups {
            if name.is_empty() || name == "???" {
                for (id, _, _) in group {
                    if has_items {
                        conn.execute(
                            "DELETE FROM character_snapshot_items WHERE item_snapshot_id = ?1",
                            [*id],
                        )?;
                    }
                    conn.execute(
                        "DELETE FROM character_item_snapshots WHERE rowid = ?1",
                        [*id],
                    )?;
                }
                continue;
            }
            let clean = group.iter().position(|(_, n, s)| n == name && s == server);
            let canon_id = group[clean.unwrap_or(0)].0;
            if group.len() == 1 && clean.is_some() {
                continue;
            }
            conn.execute(
                "UPDATE character_item_snapshots
                 SET character_name = ?1, server_name = ?2 WHERE rowid = ?3",
                rusqlite::params![name, server, canon_id],
            )?;
            // Merge (TODO 253): reassign the loser's items to the kept
            // snapshot instead of deleting them (item ids are globally
            // unique, so no PK collision) — except exact duplicates:
            // the dominant collision is the same report imported under
            // padded + clean identities, and blind reassignment would
            // double every item. Match is multiset over ALL payload
            // columns (every column except `id`/`item_snapshot_id`;
            // column-tolerant via SELECT * so minimal-fixture item
            // tables merge over whatever columns they carry). Per
            // payload, the merged count is max(kept, each loser): the
            // per-loser absorption budget stays FIXED at the pre-loser
            // merged counts — surplus copies reassigned from this loser
            // must not join the budget (they would absorb later copies
            // of the same loser and silently delete genuine surplus);
            // they carry to the next loser via `merged_payloads` only.
            let read_items = |snap_id: i64| -> Result<Vec<(i64, Vec<rusqlite::types::Value>)>> {
                let mut stmt = conn.prepare(
                    "SELECT * FROM character_snapshot_items
                     WHERE item_snapshot_id = ?1 ORDER BY id",
                )?;
                let payload_idx: Vec<usize> = stmt
                    .column_names()
                    .enumerate()
                    .filter(|(_, n)| *n != "id" && *n != "item_snapshot_id")
                    .map(|(i, _)| i)
                    .collect();
                let id_idx = stmt
                    .column_names()
                    .position(|n| n == "id")
                    .ok_or_else(|| rusqlite::Error::InvalidColumnName("id".into()))?;
                let rows = stmt
                    .query_map([snap_id], |r| {
                        let mut payload = Vec::with_capacity(payload_idx.len());
                        for &i in &payload_idx {
                            payload.push(r.get::<_, rusqlite::types::Value>(i)?);
                        }
                        Ok((r.get::<_, i64>(id_idx)?, payload))
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(rows)
            };
            let mut merged_payloads: Vec<Vec<rusqlite::types::Value>> = if has_items {
                read_items(canon_id)?.into_iter().map(|(_, p)| p).collect()
            } else {
                Vec::new()
            };
            for (id, _, _) in group {
                if *id != canon_id {
                    if has_items {
                        let mut pool = merged_payloads.clone();
                        for (item_id, payload) in read_items(*id)? {
                            if let Some(pos) = pool.iter().position(|p| p == &payload) {
                                pool.remove(pos);
                                conn.execute(
                                    "DELETE FROM character_snapshot_items WHERE id = ?1",
                                    [item_id],
                                )?;
                            } else {
                                conn.execute(
                                    "UPDATE character_snapshot_items
                                     SET item_snapshot_id = ?1 WHERE id = ?2",
                                    rusqlite::params![canon_id, item_id],
                                )?;
                                merged_payloads.push(payload.clone());
                            }
                        }
                    }
                    conn.execute(
                        "DELETE FROM character_item_snapshots WHERE rowid = ?1",
                        [*id],
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Canonicalize one distinct marker value set (TODO 263 heal): values that
/// parse as line ids rewrite to canonical `file:offset` form everywhere
/// they are stored under `update_sql`. Unparseable values stay untouched.
fn canonicalize_distinct_line_ids(
    conn: &Connection,
    select_sql: &str,
    update_sql: &str,
    healed: &mut usize,
) -> Result<()> {
    let mut stmt = conn.prepare(select_sql)?;
    let values: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    drop(stmt);
    for old in values {
        if crate::chat_twin::LineId::parse(&old).is_some() {
            let canon = crate::chat_twin::canonical_line_id(&old);
            if canon != old {
                conn.execute(update_sql, rusqlite::params![canon, old])?;
                *healed += conn.changes() as usize;
            }
        }
    }
    Ok(())
}

/// Blob-stored twin counterpart of `canonicalize_distinct_line_ids`
/// (TODO 252): values stored as BLOBs decode as UTF-8 and, when they
/// parse as line ids, rewrite to canonical `file:offset` TEXT under
/// `update_sql`. The rewrite is unconditional on parse — even a BLOB
/// whose bytes are already canonical form is stored as the wrong SQL
/// type for verbatim identity compares (`blob <> text`). Undecodable
/// or unparseable values stay untouched.
fn canonicalize_distinct_blob_line_ids(
    conn: &Connection,
    select_sql: &str,
    update_sql: &str,
    healed: &mut usize,
) -> Result<()> {
    let mut stmt = conn.prepare(select_sql)?;
    let values: Vec<Vec<u8>> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    drop(stmt);
    for old in values {
        let Ok(decoded) = String::from_utf8(old.clone()) else {
            continue;
        };
        if crate::chat_twin::LineId::parse(&decoded).is_some() {
            let canon = crate::chat_twin::canonical_line_id(&decoded);
            conn.execute(update_sql, rusqlite::params![canon, old])?;
            *healed += conn.changes() as usize;
        }
    }
    Ok(())
}

/// Heal legacy whitespace-padded twin line ids (TODO 263, blob storage
/// TODO 252): rows stored before dispatch canonicalization carry padded
/// or zero-padded ids and markers that parse in the collector but miss
/// verbatim SQL identity filters on rescan. Runs after the
/// canonicalization pass above (its copies may carry the padding).
/// Text-stored values heal for `source_line_id` and both markers;
/// BLOB-stored values heal for `source_line_id` only — marker values
/// live inside JSON, and JSON cannot hold BLOBs (`json_set` rejects
/// them, `json_extract` over JSONB returns text), so a blob-stored
/// marker is unreachable. Unparseable and undecodable values stay
/// untouched.
fn canonicalize_legacy_twin_line_ids(conn: &Connection) -> Result<()> {
    let mut healed = 0usize;
    canonicalize_distinct_line_ids(
        conn,
        "SELECT DISTINCT source_line_id FROM item_transactions
         WHERE context = 'loot' AND source = 'chat_status'
           AND typeof(source_line_id) = 'text' AND source_line_id IS NOT NULL",
        "UPDATE item_transactions SET source_line_id = ?1
         WHERE source_line_id = ?2 AND context = 'loot' AND source = 'chat_status'",
        &mut healed,
    )?;
    canonicalize_distinct_line_ids(
        conn,
        "SELECT DISTINCT json_extract(source_details, '$.claimed_by')
         FROM item_transactions
         WHERE context = 'loot' AND source = 'chat_status'
           AND json_valid(source_details, 10) = 1
           AND typeof(json_extract(source_details, '$.claimed_by')) = 'text'",
        "UPDATE item_transactions
         SET source_details = json_set(source_details, '$.claimed_by', ?1)
         WHERE context = 'loot' AND source = 'chat_status'
           AND json_valid(source_details, 10) = 1
           AND json_extract(source_details, '$.claimed_by') = ?2",
        &mut healed,
    )?;
    canonicalize_distinct_line_ids(
        conn,
        "SELECT DISTINCT json_extract(source_details, '$.english_claimed_by')
         FROM item_transactions
         WHERE context = 'loot' AND source = 'chat_status'
           AND json_valid(source_details, 10) = 1
           AND typeof(json_extract(source_details, '$.english_claimed_by')) = 'text'",
        "UPDATE item_transactions
         SET source_details = json_set(source_details, '$.english_claimed_by', ?1)
         WHERE context = 'loot' AND source = 'chat_status'
           AND json_valid(source_details, 10) = 1
           AND json_extract(source_details, '$.english_claimed_by') = ?2",
        &mut healed,
    )?;
    // BLOB-stored counterpart (TODO 252): `source_line_id` only —
    // markers are JSON values and cannot be BLOB-stored (see doc).
    canonicalize_distinct_blob_line_ids(
        conn,
        "SELECT DISTINCT source_line_id FROM item_transactions
         WHERE context = 'loot' AND source = 'chat_status'
           AND typeof(source_line_id) = 'blob' AND source_line_id IS NOT NULL",
        "UPDATE item_transactions SET source_line_id = CAST(?1 AS TEXT)
         WHERE source_line_id = ?2 AND typeof(source_line_id) = 'blob'
           AND context = 'loot' AND source = 'chat_status'",
        &mut healed,
    )?;
    if healed > 0 {
        eprintln!("[migrations] v112 canonicalized {healed} legacy padded twin line id row(s)");
    }
    Ok(())
}

/// Heal padded `source_line_id` values in the sibling ledgers
/// (`favor_events` / `quest_accepts` / `council_events`, TODO 262
/// follow-up): their `COALESCE(source_line_id, '')` unique indexes and
/// the dispatch seen-guards key on the canonical form the arms now
/// write, so a pre-canonicalization padded row would miss the guard
/// and duplicate on rescan. Groups by (index key, canonical id) over
/// text ids: the first rowid keeps the key (trimmed in place when
/// padded), later collisions delete. Unparseable and blob ids stay.
fn canonicalize_sibling_ledger_line_ids(conn: &Connection) -> Result<()> {
    let tables: [(&str, &str); 3] = [
        (
            "favor_events",
            "character_name || char(31) || server_name || char(31) || npc_key || char(31) || timestamp || char(31) || CAST(delta AS TEXT)",
        ),
        (
            "quest_accepts",
            "character_name || char(31) || server_name || char(31) || accepted_at || char(31) || CAST(quest_id AS TEXT)",
        ),
        (
            "council_events",
            "character_name || char(31) || server_name || char(31) || event_ts || char(31) || CAST(delta AS TEXT) || char(31) || kind",
        ),
    ];
    let mut healed = 0usize;
    for (table, key_expr) in tables {
        if !mig_table_exists(conn, table)? {
            continue;
        }
        let sql = format!(
            "SELECT rowid, {key_expr}, source_line_id FROM {table}
             WHERE typeof(source_line_id) = 'text' AND source_line_id IS NOT NULL
             ORDER BY rowid"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut groups: std::collections::BTreeMap<(String, String), Vec<(i64, String)>> =
            std::collections::BTreeMap::new();
        for (rowid, key, sid) in rows {
            if crate::chat_twin::LineId::parse(&sid).is_some() {
                let canon = crate::chat_twin::canonical_line_id(&sid);
                groups.entry((key, canon)).or_default().push((rowid, sid));
            }
        }
        for ((_key, canon), group) in &groups {
            let (keep_id, keep_sid) = group[0].clone();
            // quest_name is the one payload column outside the quest
            // unique key: a deleted duplicate may carry the resolved
            // name the keeper lacks — preserve the first non-NULL name
            // onto the keeper before deleting (matches the dispatch
            // best-effort name resolution; NULL is the tolerated state).
            if table == "quest_accepts" && group.len() > 1 {
                let keeper_name: Option<String> = conn.query_row(
                    "SELECT quest_name FROM quest_accepts WHERE rowid = ?1",
                    [keep_id],
                    |r| r.get(0),
                )?;
                if keeper_name.is_none() {
                    for (rowid, _) in &group[1..] {
                        let extra_name: Option<String> = conn.query_row(
                            "SELECT quest_name FROM quest_accepts WHERE rowid = ?1",
                            [*rowid],
                            |r| r.get(0),
                        )?;
                        if let Some(name) = extra_name {
                            conn.execute(
                                "UPDATE quest_accepts SET quest_name = ?1 WHERE rowid = ?2",
                                rusqlite::params![name, keep_id],
                            )?;
                            break;
                        }
                    }
                }
            }
            for (rowid, _) in &group[1..] {
                conn.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [*rowid])?;
                healed += conn.changes() as usize;
            }
            if keep_sid != *canon {
                conn.execute(
                    &format!("UPDATE {table} SET source_line_id = ?1 WHERE rowid = ?2"),
                    rusqlite::params![canon, keep_id],
                )?;
                healed += conn.changes() as usize;
            }
        }
    }
    if healed > 0 {
        eprintln!(
            "[migrations] v112 canonicalized {healed} legacy padded sibling-ledger line id row(s)"
        );
    }
    Ok(())
}

/// Migration V112: repair historical chat-loot twin rows and expose typed
/// twin markers.
///
/// 1. Adds VIRTUAL generated columns for the `json_twin`, `claimed_by` and
///    `english_claimed_by` markers (the V60 `survey_use_id` pattern: typed,
///    indexable reads with no write-path change and no second source of
///    truth).
/// 2. Canonicalizes completed JSON-first pairs: a row carrying both
///    `json_twin` and `english_claimed_by` is really the English receipt
///    (its JSON peer claimed it), so the English line id becomes
///    `source_line_id` and the JSON line id moves into `claimed_by` — the
///    shape the English-first path already writes.
/// 3. Deletes orphaned English rows left by the pre-fix convergence bug:
///    unclaimed English rows paired FIFO by offset with an unclaimed pending
///    JSON row of the same key. The repair is one-shot (version-gated) and
///    irreversible: adjacency plus key is necessary but not sufficient
///    evidence of twin identity, and the deleted rows are queued for a
///    user-facing release-notes note (TODO reminder). A direct re-run is not
///    idempotent: a JSON peer left pending can pair another English row.
///
fn migration_v112_collapse_orphaned_loot_twins(conn: &Connection) -> Result<()> {
    // Rebuild the V60 survey column first so every query below sees the
    // json_valid-guarded expression (folded from the former V113).
    //
    // V60 materialized `CAST(json_extract(source_details, '$.survey_use_id') AS
    // INTEGER)` as a VIRTUAL generated column. SQLite evaluates a generated
    // column on every INSERT/UPDATE of the row, so a row with malformed
    // `source_details` (a truncated write, an import) aborts the whole
    // statement with "malformed JSON" before any application-level guard
    // runs. The V112 marker columns already guard themselves; this closes
    // the last unguarded generated column. SQLite cannot alter a generated
    // column's expression, so the repair drops the partial index, drops the
    // column, re-adds it guarded and recreates the index. No stored data is
    // touched (the column is VIRTUAL); the index is rebuilt once.
    // Minimal fixtures may not have the ledger (or the V60 column): skip.
    let has_column: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo('item_transactions')
                        WHERE name = 'survey_use_id')",
        [],
        |r| r.get(0),
    )?;
    if has_column {
        conn.execute_batch(
            "DROP INDEX IF EXISTS idx_item_tx_survey_use;
             ALTER TABLE item_transactions DROP COLUMN survey_use_id;
             ALTER TABLE item_transactions ADD COLUMN survey_use_id INTEGER
                 GENERATED ALWAYS AS
                 (CASE WHEN json_valid(source_details, 10)
                       THEN CAST(json_extract(source_details, '$.survey_use_id') AS INTEGER)
                  END)
                 VIRTUAL;
             CREATE INDEX IF NOT EXISTS idx_item_tx_survey_use
                 ON item_transactions(survey_use_id)
                 WHERE survey_use_id IS NOT NULL;",
        )?;
    }
    // Legacy whitespace normalization (TODO 54): padded identity rows in
    // user_characters / character_item_snapshots merge onto their trimmed
    // identity before anything resolves against them.
    normalize_padded_identity_rows(conn)?;
    // Sibling-ledger padded-id heal (TODO 262 follow-up): independent
    // tables, per-table existence-guarded inside — runs before the
    // item_transactions gate below so minimal fixtures heal too.
    canonicalize_sibling_ledger_line_ids(conn)?;
    let has_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'item_transactions')",
        [],
        |r| r.get(0),
    )?;
    if !has_table {
        return Ok(());
    }
    // Typed twin-marker columns (idempotent: tests call this function
    // directly more than once). VIRTUAL generated columns over
    // source_details keep the JSON as the single source of truth.
    let marker_columns: [(&str, &str); 3] = [
        (
            "twin_json",
            // Only a JSON `true` counts as pending (TODO 242): 0/false
            // markers read NULL so `twin_json IS NOT NULL` filters mean
            // truly pending. Writers only ever write `true`.
            "ALTER TABLE item_transactions ADD COLUMN twin_json INTEGER
                 GENERATED ALWAYS AS (CASE WHEN json_valid(source_details, 10)
                     AND json_type(source_details, '$.json_twin') = 'true'
                     THEN 1 END) VIRTUAL",
        ),
        (
            "twin_claimed_by",
            // Present-but-null markers read as the empty sentinel, not
            // SQL NULL (TODO 237): an erased marker is unreadable
            // evidence and collectors fail closed on the unparseable
            // sentinel; an absent key stays NULL.
            "ALTER TABLE item_transactions ADD COLUMN twin_claimed_by TEXT
                 GENERATED ALWAYS AS (CASE WHEN json_valid(source_details, 10) THEN
                     CASE WHEN json_type(source_details, '$.claimed_by') IS NULL THEN NULL
                          ELSE COALESCE(json_extract(source_details, '$.claimed_by'), '') END
                 END) VIRTUAL",
        ),
        (
            "twin_english_claimed_by",
            // Same present-null '' sentinel as twin_claimed_by above
            // (TODO 237): readers must treat '' as present-unreadable
            // evidence, never as an id (the canonicalization UPDATE
            // below excludes it explicitly).
            "ALTER TABLE item_transactions ADD COLUMN twin_english_claimed_by TEXT
                 GENERATED ALWAYS AS (CASE WHEN json_valid(source_details, 10) THEN
                     CASE WHEN json_type(source_details, '$.english_claimed_by') IS NULL THEN NULL
                          ELSE COALESCE(json_extract(source_details, '$.english_claimed_by'), '') END
                 END) VIRTUAL",
        ),
    ];
    for (name, ddl) in marker_columns {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo('item_transactions') WHERE name = ?1)",
            [name],
            |r| r.get(0),
        )?;
        if !exists {
            conn.execute_batch(ddl)?;
        }
    }
    // Completed JSON-first pairs: canonicalize to the English-first shape.
    // UPDATE assignment expressions read the pre-update row, so the
    // `source_line_id` on the json_set right-hand side is the JSON line id.
    // `source_line_id IS NOT NULL` guards a malformed pair whose JSON line id
    // was unparseable at write time: `json_set(..., '$.claimed_by', NULL)`
    // stores JSON null, which would erase the peer reference and strip the
    // markers that keep the row out of the orphan pass.
    conn.execute(
        "UPDATE item_transactions
            SET source_line_id = twin_english_claimed_by,
               source_details = json_set(
                    json_remove(
                        CASE WHEN json_valid(source_details, 10)
                             THEN source_details ELSE '{}' END,
                        '$.json_twin', '$.english_claimed_by'),
                    '$.claimed_by', source_line_id)
          WHERE context = 'loot' AND source = 'chat_status'
            AND twin_json IS NOT NULL
            AND twin_english_claimed_by IS NOT NULL
            AND twin_english_claimed_by <> ''
            AND source_line_id IS NOT NULL
            AND typeof(source_line_id) = 'text'",
        [],
    )?;
    // Heal legacy padded ids/markers the copies above may carry (TODO 263).
    canonicalize_legacy_twin_line_ids(conn)?;
    // Group unclaimed English receipts once (was O(K^2) key scans).
    let mut english_stmt = conn.prepare(
        "SELECT rowid, timestamp, character_name, server_name, item_name, quantity, source_line_id,
                CASE WHEN source_details IS NULL THEN NULL
                     ELSE CAST(json(source_details) AS BLOB) END
         FROM item_transactions
         WHERE context = 'loot' AND source = 'chat_status'
           AND from_name IS NULL AND from_entity_id IS NULL
           AND twin_json IS NULL AND twin_claimed_by IS NULL
           AND CASE WHEN source_details IS NULL THEN 1
                    WHEN json_valid(source_details, 10) = 1
                    THEN survey_use_id IS NULL
                    ELSE 0 END",
    )?;
    type EnglishRow = (
        i64,
        String,
        String,
        String,
        String,
        i64,
        Option<String>,
        Option<Vec<u8>>,
    );
    let english_rows: Vec<EnglishRow> = english_stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                crate::chat_twin::utf8_marker(r.get_ref(6)?),
                r.get(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(english_stmt);
    if english_rows.is_empty() {
        return Ok(());
    }
    type TwinKey = (String, String, String, String, i64);
    let mut groups: std::collections::HashMap<TwinKey, Vec<(i64, crate::chat_twin::LineId)>> =
        std::collections::HashMap::new();
    for (rowid, ts, cn, sv, it, q, lid, details_text) in english_rows {
        // Deep-validate before eligibility by absence (TODO 245/230):
        // corrupted-structure JSONB can pass json_valid(...,10) and
        // json_type='object' while members become unextractable (a
        // flipped key byte renames the member), so a survey-tagged row
        // would read untagged above and be DELETED here. The JSON text
        // form re-parsed by serde rejects invalid-UTF-8 payloads and
        // structurally broken members SQL validation tolerates; such
        // rows stay, exactly like the SQL-ineligible ones.
        if let Some(bytes) = &details_text
            && serde_json::from_slice::<serde_json::Value>(bytes).is_err()
        {
            continue;
        }
        let Some(line) = lid.as_deref().and_then(crate::chat_twin::LineId::parse) else {
            continue;
        };
        groups
            .entry((ts, cn, sv, it, q))
            .or_default()
            .push((rowid, line));
    }
    // Statements prepared once, reused for every key group.
    let mut json_stmt = conn.prepare(
        "SELECT t.source_line_id,
                CASE WHEN t.source_details IS NULL THEN NULL
                     ELSE CAST(json(t.source_details) AS BLOB) END
         FROM item_transactions t
         WHERE t.context = 'loot' AND t.source = 'chat_status'
           AND t.timestamp = ?1 AND t.character_name = ?2 AND t.server_name = ?3
           AND t.item_name = ?4 AND t.quantity = ?5
           AND t.twin_json IS NOT NULL AND t.twin_english_claimed_by IS NULL
           AND CASE WHEN t.source_details IS NULL THEN 1
                    WHEN json_valid(t.source_details, 10) = 1
                    THEN t.survey_use_id IS NULL
                    ELSE 0 END
         ORDER BY t.rowid",
    )?;
    let mut all_stmt = conn.prepare(
        "SELECT source_line_id, twin_claimed_by, twin_english_claimed_by
         FROM item_transactions
         WHERE context = 'loot' AND source = 'chat_status'
           AND timestamp = ?1 AND character_name = ?2 AND server_name = ?3
           AND item_name = ?4 AND quantity = ?5",
    )?;
    let mut repaired = 0usize;
    for ((ts, cn, sv, it, q), eng) in &groups {
        let raw_json: Vec<(Option<String>, Option<Vec<u8>>)> = json_stmt
            .query_map(rusqlite::params![ts, cn, sv, it, q], |r| {
                Ok((crate::chat_twin::utf8_marker(r.get_ref(0)?), r.get(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        // Row indices identify JSON entries for pair_twins; it sorts by offset.
        // Pending-side deep-validate mirrors the English side (TODO 245):
        // corrupted-structure details read unclaimed/untagged at SQL
        // level; serde-unparseable rows never pair (their English twins
        // survive), exactly like the SQL-ineligible ones.
        let json: Vec<(i64, crate::chat_twin::LineId)> = raw_json
            .iter()
            .enumerate()
            .filter_map(|(idx, (raw, details_text))| {
                if let Some(bytes) = details_text
                    && serde_json::from_slice::<serde_json::Value>(bytes).is_err()
                {
                    return None;
                }
                raw.as_deref()
                    .and_then(crate::chat_twin::LineId::parse)
                    .map(|line| (idx as i64, line))
            })
            .collect();
        if json.is_empty() {
            continue;
        }
        let mut offsets: Vec<crate::chat_twin::LineId> = Vec::new();
        let mut offset_unreadable = false;
        let mut offset_rows = all_stmt.query(rusqlite::params![ts, cn, sv, it, q])?;
        while let Some(row) = offset_rows.next()? {
            for idx in 0..3 {
                // Fail closed like the live collector
                // (`collect_same_key_offsets`): a present-but-unreadable
                // marker (undecodable blob, unparseable text) is evidence
                // this pass cannot see, and pairing without it could
                // delete an English row a readable interleaving offset
                // would have blocked. Skip this key group instead of
                // aborting the whole upgrade; SQL NULL is a legitimately
                // absent marker and stays invisible.
                match row.get_ref(idx)? {
                    rusqlite::types::ValueRef::Null => {}
                    value => {
                        match crate::chat_twin::utf8_marker(value)
                            .as_deref()
                            .and_then(crate::chat_twin::LineId::parse)
                        {
                            Some(line) => offsets.push(line),
                            None => offset_unreadable = true,
                        }
                    }
                }
            }
        }
        if offset_unreadable {
            continue;
        }
        for (english_rowid, _json_idx) in crate::chat_twin::pair_twins(eng, &json, &offsets) {
            conn.execute(
                "DELETE FROM item_transactions WHERE rowid = ?1",
                [english_rowid],
            )?;
            repaired += 1;
        }
    }
    if repaired > 0 {
        eprintln!("[migrations] v112 removed {repaired} orphaned chat-loot English twin row(s)");
    }
    Ok(())
}

/// Canonicalize every distinct raw build-planner key during the v111 upgrade
/// through the shared canonicalizer. Covers legacy `Name@Unknown` fallback
/// keys as well as whitespace-padded/non-canonical legacy server scopes.
/// Presets are user-authored and all follow in place; remembered gear
/// conflicts keep the existing canonical/real-server row. Missing tables in
/// minimal fixtures are skipped.
fn normalize_planner_character_identity(conn: &Connection) -> Result<()> {
    super::character_identity::canonicalize_planner_identities(conn)
}

/// Migration V115: absolute currency quantity history (`currency_quantity_history`).
///
/// Creates the point-in-time series for all currencies (plan
/// `docs/plans/owned-quantity-tracking.md`, Phases 1–2) and backfills
/// existing `character_snapshots` / `character_currencies` rows in
/// chronological order. Timestamps normalize to space-format naive UTC; each
/// row's delta is measured against the previous point for that
/// character/server/currency (0 for the first point). Future writes come from
/// report import, live chat events, periodic snapshots, and session
/// boundaries (see `db::currency_history_commands`). Lifecycle:
/// `SCOPED_TABLES` (delete + rename coverage), never `PURGE_TABLES`.
fn migration_v115_currency_quantity_history(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS currency_quantity_history (
            timestamp TEXT NOT NULL,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            currency_key TEXT NOT NULL,
            amount INTEGER NOT NULL,
            delta INTEGER NOT NULL,
            source TEXT NOT NULL,
            derived INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (timestamp, character_name, server_name, currency_key)
        );
        CREATE INDEX IF NOT EXISTS idx_currency_quantity_history_lookup
            ON currency_quantity_history(character_name, server_name, currency_key, timestamp);",
    )?;

    // Partial/minimal upgrade fixtures may not carry the snapshot tables
    // (v107/v110/v111 upgrade tests create only the tables their path reads).
    // No source rows exist there, so skip the backfill instead of failing.
    let has_backfill_source: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshots')
            AND EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_currencies')",
        [],
        |row| row.get(0),
    )?;
    if !has_backfill_source {
        return Ok(());
    }

    let mut rows: Vec<(String, String, String, String, i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT cs.character_name, cs.server_name, cs.snapshot_timestamp,
                    cc.currency_key, cc.amount, cs.id
             FROM character_currencies cc
             JOIN character_snapshots cs ON cs.id = cc.snapshot_id
             ORDER BY cs.character_name, cs.server_name, cc.currency_key,
                      cs.snapshot_timestamp, cs.id",
        )?;
        let mapped = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let collected = mapped.collect::<Result<Vec<_>, _>>()?;
        collected
            .into_iter()
            .map(|(character, server, raw_ts, key, amount, id)| {
                (
                    character.trim().to_string(),
                    server.trim().to_string(),
                    super::game_state_commands::normalize_contract_ts(&raw_ts),
                    key.trim().to_string(),
                    amount,
                    id,
                )
            })
            .collect()
    };
    rows.sort_by(|a, b| (&a.0, &a.1, &a.3, &a.2, a.5).cmp(&(&b.0, &b.1, &b.3, &b.2, b.5)));
    let mut previous: std::collections::HashMap<(String, String, String), i64> =
        std::collections::HashMap::new();
    for (character, server, timestamp, key, amount, _id) in rows {
        if character.is_empty() || server.is_empty() || key.is_empty() {
            continue;
        }
        let prev_key = (character.clone(), server.clone(), key.clone());
        let delta = previous.get(&prev_key).map_or(0, |prev| amount - prev);
        let inserted = conn.execute(
            "INSERT OR IGNORE INTO currency_quantity_history
                (timestamp, character_name, server_name, currency_key, amount, delta, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'snapshot_import')",
            rusqlite::params![timestamp, character, server, key, amount, delta],
        )?;
        if inserted > 0 {
            previous.insert(prev_key, amount);
        }
    }
    Ok(())
}

/// Migration V116: absolute item quantity history (`item_quantity_history`).
///
/// Creates the point-in-time item ownership series (plan
/// `docs/plans/owned-quantity-tracking.md`, Phases 4–5) and backfills
/// existing `character_item_snapshots` / `character_snapshot_items` rows in
/// normalized timestamp order (`id` tiebreak), collapsing snapshots that
/// normalize to the same timestamp. Each snapshot aggregates stack sizes per
/// item name into inventory vs storage counts; timestamps normalize to
/// space-format naive UTC; `snapshot_type = 'import'`. Future writes come from
/// inventory report import, periodic game-state snapshots, and historical
/// report-file backfill (see `db::item_quantity_history_commands`).
/// Lifecycle: `SCOPED_TABLES`, never `PURGE_TABLES`.
fn migration_v116_item_quantity_history(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS item_quantity_history (
            timestamp TEXT NOT NULL,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            item_name TEXT NOT NULL,
            item_type_id INTEGER,
            inventory_count INTEGER NOT NULL DEFAULT 0,
            storage_count INTEGER NOT NULL DEFAULT 0,
            total_count INTEGER NOT NULL DEFAULT 0,
            snapshot_type TEXT NOT NULL,
            PRIMARY KEY (timestamp, character_name, server_name, item_name)
        );
        CREATE INDEX IF NOT EXISTS idx_item_quantity_history_lookup
            ON item_quantity_history(character_name, server_name, item_name, timestamp);
        CREATE INDEX IF NOT EXISTS idx_item_quantity_history_chrono
            ON item_quantity_history(character_name, server_name, timestamp);
        CREATE TABLE IF NOT EXISTS item_quantity_history_snapshots (
            timestamp TEXT NOT NULL,
            character_name TEXT NOT NULL,
            server_name TEXT NOT NULL,
            snapshot_type TEXT NOT NULL,
            PRIMARY KEY (timestamp, character_name, server_name)
        );
        CREATE INDEX IF NOT EXISTS idx_item_quantity_history_snapshots_lookup
            ON item_quantity_history_snapshots(character_name, server_name, timestamp);",
    )?;

    let has_backfill_source: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_item_snapshots')
            AND EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'character_snapshot_items')",
        [],
        |row| row.get(0),
    )?;
    if !has_backfill_source {
        return Ok(());
    }

    let mut snapshots: Vec<(i64, String, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, character_name, server_name, snapshot_timestamp
             FROM character_item_snapshots
             ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    snapshots.sort_by(|a, b| {
        let ta = super::game_state_commands::normalize_contract_ts(&a.3);
        let tb = super::game_state_commands::normalize_contract_ts(&b.3);
        (ta, a.0).cmp(&(tb, b.0))
    });

    // Last positive item set per identity so a sold-out item gets a zero row
    // at the next snapshot instead of flat-lining at its last observed count.
    type PositiveItems = Vec<(String, Option<i64>)>;
    let mut previous_positive: std::collections::HashMap<(String, String), PositiveItems> =
        std::collections::HashMap::new();
    let mut seen_snapshots: std::collections::HashSet<(String, String, String)> =
        std::collections::HashSet::new();

    for (snapshot_id, character, server, raw_ts) in snapshots {
        let character = character.trim();
        let server = server.trim();
        if character.is_empty() || server.is_empty() {
            continue;
        }
        let timestamp = super::game_state_commands::normalize_contract_ts(&raw_ts);
        if !seen_snapshots.insert((character.to_string(), server.to_string(), timestamp.clone())) {
            continue;
        }
        conn.execute(
            "INSERT OR IGNORE INTO item_quantity_history_snapshots
                (timestamp, character_name, server_name, snapshot_type)
             VALUES (?1, ?2, ?3, 'import')",
            rusqlite::params![timestamp, character, server],
        )?;
        let grouped: Vec<(String, Option<i64>, i64, i64)> = {
            let mut stmt = conn.prepare(
                "SELECT item_name, type_id, stack_size, is_in_inventory
                 FROM character_snapshot_items
                 WHERE item_snapshot_id = ?1",
            )?;
            let rows = stmt.query_map([snapshot_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Some(row.get::<_, i64>(1)?),
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)? != 0,
                ))
            })?;
            let raw: Vec<(String, Option<i64>, i64, bool)> = rows.collect::<Result<Vec<_>, _>>()?;
            super::item_quantity_history_commands::aggregate_item_report_items(&raw)
        };
        let mut current_names: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut current_positive: Vec<(String, Option<i64>)> = Vec::new();
        for (item_name, type_id, inventory_count, storage_count) in &grouped {
            let item_name = item_name.trim();
            if item_name.is_empty() {
                continue;
            }
            current_names.insert(item_name.to_string());
            let total = inventory_count + storage_count;
            if total > 0 {
                current_positive.push((item_name.to_string(), *type_id));
            }
            conn.execute(
                "INSERT OR IGNORE INTO item_quantity_history
                    (timestamp, character_name, server_name, item_name, item_type_id,
                     inventory_count, storage_count, total_count, snapshot_type)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'import')",
                rusqlite::params![
                    timestamp,
                    character,
                    server,
                    item_name,
                    type_id,
                    inventory_count,
                    storage_count,
                    total
                ],
            )?;
        }
        let identity = (character.to_string(), server.to_string());
        if let Some(previous) = previous_positive.remove(&identity) {
            for (prev_name, prev_type) in previous {
                if current_names.contains(&prev_name) {
                    continue;
                }
                conn.execute(
                    "INSERT OR IGNORE INTO item_quantity_history
                        (timestamp, character_name, server_name, item_name, item_type_id,
                         inventory_count, storage_count, total_count, snapshot_type)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, 0, 'import')",
                    rusqlite::params![timestamp, character, server, prev_name, prev_type],
                )?;
            }
        }
        previous_positive.insert(identity, current_positive);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn survey_use_id_guard_tolerates_malformed_details() {
        // Migrated schema: V112's inline rebuild installed the guarded
        // column, so malformed rows insert instead of aborting.
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, source_details)
             VALUES ('26-11-17 08:50:27', 'Alice', 'Dreva', 'Toxic Sludge', 1,
                     'loot', 'chat_status', '{\"survey_use_id\":7}'),
                    ('26-11-17 08:50:27', 'Alice', 'Dreva', 'Toxic Sludge', 1,
                     'loot', 'chat_status', '{\"survey_use_id\":8,}'),
                    ('26-11-17 08:50:27', 'Alice', 'Dreva', 'Toxic Sludge', 1,
                     'loot', 'chat_status', jsonb('{\"survey_use_id\":9}')),
                    ('26-11-17 08:50:27', 'Alice', 'Dreva', 'Toxic Sludge', 1,
                     'loot', 'chat_status', 'not-json');",
        )
        .unwrap();
        let ids: Vec<Option<i64>> = {
            let mut stmt = c
                .prepare("SELECT survey_use_id FROM item_transactions ORDER BY id")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        // JSON5 and JSONB rows kept their id: json_valid(x, 10) accepts JSON5
        // text and strictly conforming JSONB, unlike the strict default. Exact
        // parity with json_extract is still not expressible via flags (the
        // validator cannot inspect JSONB text payloads).
        assert_eq!(ids, vec![Some(7), Some(8), Some(9), None]);
        let index: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_item_tx_survey_use'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(index, 1, "partial index recreated");
        let index_sql: String = c
            .query_row(
                "SELECT sql FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_item_tx_survey_use'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            index_sql.contains("ON item_transactions(survey_use_id)"),
            "{index_sql}"
        );
        assert!(
            index_sql.contains("WHERE survey_use_id IS NOT NULL"),
            "{index_sql}"
        );
    }

    /// Recreate the original chat_messages + external-content FTS setup with the
    /// *old, buggy* delete trigger, so we can prove v57 repairs it.
    fn setup_legacy_chat_fts() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE chat_messages (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 message TEXT NOT NULL,
                 sender TEXT
             );
             CREATE VIRTUAL TABLE chat_messages_fts USING fts5(
                 message, sender, content=chat_messages, content_rowid=id
             );
             CREATE TRIGGER chat_messages_fts_insert AFTER INSERT ON chat_messages BEGIN
                 INSERT INTO chat_messages_fts(rowid, message, sender)
                 VALUES (new.id, new.message, new.sender);
             END;
             -- the buggy idiom v57 replaces
             CREATE TRIGGER chat_messages_fts_delete AFTER DELETE ON chat_messages BEGIN
                 DELETE FROM chat_messages_fts WHERE rowid = old.id;
             END;",
        )
        .unwrap();
        c
    }

    #[test]
    fn v57_delete_trigger_removes_fts_and_docsize_entries() {
        let c = setup_legacy_chat_fts();
        c.execute(
            "INSERT INTO chat_messages(message, sender) VALUES ('hello world', 'alice')",
            rusqlite::params![],
        )
        .unwrap();
        c.execute(
            "INSERT INTO chat_messages(message, sender) VALUES ('goodbye world', 'bob')",
            rusqlite::params![],
        )
        .unwrap();

        migration_v57_fix_chat_fts_delete_triggers(&c).unwrap();

        // Delete one message; the corrected trigger must purge it from the index.
        c.execute("DELETE FROM chat_messages WHERE sender = 'alice'", [])
            .unwrap();

        // No orphan left behind in the docsize shadow table.
        let docsize: i64 = c
            .query_row("SELECT COUNT(*) FROM chat_messages_fts_docsize", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(docsize, 1, "deleted row must not leave a docsize orphan");

        // The deleted message is no longer searchable; the survivor still is.
        let hits_hello: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM chat_messages_fts WHERE chat_messages_fts MATCH 'hello'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits_hello, 0);
        let hits_goodbye: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM chat_messages_fts WHERE chat_messages_fts MATCH 'goodbye'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits_goodbye, 1);
    }

    /// Recreate the original `milking_timers` schema (zone as a PK part) so we
    /// can prove v63 collapses the per-zone duplicate rows into one per cow.
    /// Exercises `get_harvest_almanac_for` itself (frozen now) instead of a
    /// hand-mirrored SELECT — the mirror drifted when the reader gained
    /// effective-current ordering, and a mismatch only shows up at runtime.
    #[test]
    fn v66_harvest_almanac_round_trips() {
        let c = Connection::open_in_memory().unwrap();
        migration_v66_harvest_almanac(&c).unwrap();

        c.execute_batch(
            "INSERT INTO harvest_almanac
                 (character_name, server_name, monster_name, description, event_start, event_end, is_current, captured_at)
             VALUES
                 ('oddio','Arisetsu','Skeleton Swordsmen','Seek out skeletal swordsmen.',NULL,'2026-07-29T03:59:26+00:00',1,'2026-07-28T05:57:26+00:00'),
                 ('oddio','Arisetsu','Rock Elementals',NULL,'2026-07-29T03:00:00+00:00',NULL,0,'2026-07-28T05:57:26+00:00'),
                 ('someone-else','Arisetsu','Wolves',NULL,NULL,NULL,1,'2026-07-28T05:57:26+00:00');",
        )
        .unwrap();

        // Frozen now sits between capture (07-28 05:57) and the Skeleton end
        // (07-29): every fixture row is live, so stored order decides.
        // Exercises get_harvest_almanac_for itself instead of a hand-mirror.
        let rows = crate::db::game_state_commands::get_harvest_almanac_for(
            &c,
            "oddio",
            "Arisetsu",
            "2026-07-28 06:00:00",
        )
        .unwrap();
        let rows: Vec<(String, Option<String>, bool)> = rows
            .into_iter()
            .map(|r| (r.monster_name, r.description, r.is_current))
            .collect();

        // Scoped to the character, current focus first.
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, "Skeleton Swordsmen");
        assert!(rows[0].2);
        assert_eq!(rows[0].1.as_deref(), Some("Seek out skeletal swordsmen."));
        assert_eq!(rows[1].0, "Rock Elementals");
        assert!(!rows[1].2);
        assert_eq!(rows[1].1, None);
    }

    /// v67 has to leave existing food rows readable (so the Gourmand screen
    /// still works before the CDN rebuild lands) *and* clear `cdn_version`, or
    /// the startup persist short-circuits and the new columns stay empty.
    #[test]
    fn v67_defaults_food_sources_and_forces_a_cdn_rebuild() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE foods (
                 item_id     INTEGER PRIMARY KEY,
                 name        TEXT NOT NULL,
                 icon_id     INTEGER,
                 food_category TEXT NOT NULL,
                 food_level  INTEGER NOT NULL,
                 gourmand_req INTEGER,
                 effect_descs TEXT NOT NULL,
                 keywords    TEXT NOT NULL,
                 value       REAL
             );
             CREATE TABLE cdn_version (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 version INTEGER NOT NULL,
                 loaded_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO foods VALUES (6090,'Basic Pumpkin Pie',5763,'Meal',50,15,'[]','[]',180);
             INSERT INTO cdn_version (id, version) VALUES (1, 412);",
        )
        .unwrap();

        migration_v67_food_sources(&c).unwrap();

        let (kinds, skills): (String, String) = c
            .query_row(
                "SELECT source_kinds, craft_skills FROM foods WHERE item_id = 6090",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kinds, "[]");
        assert_eq!(skills, "[]");

        let versions: i64 = c
            .query_row("SELECT COUNT(*) FROM cdn_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            versions, 0,
            "cdn_version must be cleared to force a repersist"
        );
    }

    /// v70 repairs the token drift where CDN 486 writes `'Instant Snack'` but
    /// the Gourmand screen matches `'Instant-Snack'`. Untouched categories — the
    /// already-canonical ones and anything unknown — must survive verbatim.
    #[test]
    fn v70_canonicalises_instant_snack_categories() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE foods (
                 item_id     INTEGER PRIMARY KEY,
                 name        TEXT NOT NULL,
                 icon_id     INTEGER,
                 food_category TEXT NOT NULL,
                 food_level  INTEGER NOT NULL,
                 gourmand_req INTEGER,
                 effect_descs TEXT NOT NULL,
                 keywords    TEXT NOT NULL,
                 value       REAL
             );
             INSERT INTO foods VALUES (1,'Honey',1,'Instant Snack',5,NULL,'[]','[]',10);
             INSERT INTO foods VALUES (2,'Large Strawberry',2,'instant snack',5,NULL,'[]','[]',10);
             INSERT INTO foods VALUES (3,'Cleaned Shrimp',3,'Instant-Snack',5,NULL,'[]','[]',10);
             INSERT INTO foods VALUES (4,'Basic Pumpkin Pie',4,'Meal',50,15,'[]','[]',180);
             INSERT INTO foods VALUES (5,'Mystery Brunch',5,'Brunch',1,NULL,'[]','[]',5);",
        )
        .unwrap();

        migration_v70_canonical_food_categories(&c).unwrap();

        let category = |id: i64| -> String {
            c.query_row(
                "SELECT food_category FROM foods WHERE item_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(category(1), "Instant-Snack");
        assert_eq!(
            category(2),
            "Instant-Snack",
            "case-insensitive, separator-agnostic"
        );
        assert_eq!(category(3), "Instant-Snack");
        assert_eq!(category(4), "Meal");
        assert_eq!(category(5), "Brunch", "unknown categories stay as-is");

        // Idempotent: a second run changes nothing.
        migration_v70_canonical_food_categories(&c).unwrap();
        let changed: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM foods WHERE food_category = 'Instant-Snack'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(changed, 3);
    }

    fn setup_legacy_milking_timers() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE milking_timers (
                 character_name TEXT NOT NULL,
                 server_name TEXT NOT NULL,
                 cow_name TEXT NOT NULL,
                 zone TEXT NOT NULL,
                 last_milked_at TEXT NOT NULL,
                 PRIMARY KEY (character_name, server_name, cow_name, zone)
             );",
        )
        .unwrap();
        c
    }

    #[test]
    fn v63_merges_per_zone_duplicate_cows() {
        let c = setup_legacy_milking_timers();
        // Homer recorded twice: once with a real zone (older), once while the
        // area was still unknown (newer). Cookie only has an unknown-zone row.
        // Bessie lives in a genuinely different zone and must survive alongside.
        c.execute_batch(
            "INSERT INTO milking_timers VALUES
                 ('Me','Alpha','Homer','Red Wing Casino','2026-07-20T10:00:00+00:00'),
                 ('Me','Alpha','Homer','','2026-07-20T10:56:00+00:00'),
                 ('Me','Alpha','Cookie','','2026-07-20T09:00:00+00:00'),
                 ('Me','Alpha','Bessie','Serbule','2026-07-20T08:00:00+00:00');",
        )
        .unwrap();

        migration_v63_milking_timers_per_cow(&c).unwrap();

        // One row per cow now.
        let total: i64 = c
            .query_row("SELECT COUNT(*) FROM milking_timers", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 3, "each cow collapses to a single row");

        // Homer keeps the most recent milk time and the most recent *non-empty* zone.
        let (zone, last): (String, String) = c
            .query_row(
                "SELECT zone, last_milked_at FROM milking_timers WHERE cow_name = 'Homer'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(zone, "Red Wing Casino");
        assert_eq!(last, "2026-07-20T10:56:00+00:00");

        // Cookie only ever had an unknown zone — stays blank.
        let cookie_zone: String = c
            .query_row(
                "SELECT zone FROM milking_timers WHERE cow_name = 'Cookie'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cookie_zone, "");

        // The new key is per-cow: re-milking Homer from another zone updates the
        // single row instead of inserting a second one. This mirrors
        // `chat_status_dispatch::record_cow_milk_session` — keep the two in step.
        c.execute(
            "INSERT INTO milking_timers (character_name, server_name, cow_name, zone, last_milked_at)
             VALUES ('Me','Alpha','Homer','Serbule','2026-07-20T11:30:00+00:00')
             ON CONFLICT(character_name, server_name, cow_name) DO UPDATE SET
                last_milked_at = MAX(excluded.last_milked_at, milking_timers.last_milked_at),
                zone = CASE WHEN excluded.zone != '' THEN excluded.zone ELSE milking_timers.zone END",
            rusqlite::params![],
        )
        .unwrap();
        let homer_rows: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM milking_timers WHERE cow_name = 'Homer'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(homer_rows, 1, "re-milk upserts, never duplicates");

        // The same statement replayed with an *older* stamp (a catch-up replay of
        // an old chat log) must not push the cooldown back, and must still learn a
        // previously-unknown zone.
        c.execute(
            "INSERT INTO milking_timers (character_name, server_name, cow_name, zone, last_milked_at)
             VALUES ('Me','Alpha','Cookie','Serbule','2026-07-20T07:00:00+00:00')
             ON CONFLICT(character_name, server_name, cow_name) DO UPDATE SET
                last_milked_at = MAX(excluded.last_milked_at, milking_timers.last_milked_at),
                zone = CASE WHEN excluded.zone != '' THEN excluded.zone ELSE milking_timers.zone END",
            rusqlite::params![],
        )
        .unwrap();
        c.execute(
            "INSERT INTO milking_timers (character_name, server_name, cow_name, zone, last_milked_at)
             VALUES ('Me','Alpha','Cookie','Eltibule','2026-07-20T06:00:00+00:00')
             ON CONFLICT(character_name, server_name, cow_name) DO UPDATE SET
                last_milked_at = MAX(excluded.last_milked_at, milking_timers.last_milked_at),
                zone = CASE WHEN excluded.zone != '' THEN excluded.zone ELSE milking_timers.zone END",
            rusqlite::params![],
        )
        .unwrap();
        let (zone, last): (String, String) = c
            .query_row(
                "SELECT zone, last_milked_at FROM milking_timers WHERE cow_name = 'Cookie'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        // Cookie already had a newer stamp (09:00 from the merge), so both the
        // 07:00 row and the 06:00 replay must leave it alone — while the zone
        // still learns from the replayed lines.
        assert_eq!(
            last, "2026-07-20T09:00:00+00:00",
            "older stamps must not move the cooldown back"
        );
        assert_eq!(zone, "Eltibule", "zone still learns from the replayed line");
    }

    #[test]
    fn milking_dedup_migration_collapses_duplicates_and_installs_the_key() {
        let c = setup_legacy_milking_timers();
        assert!(migration_v36_player_milking_log(&c).is_ok());
        assert!(migration_v38_self_milking(&c).is_ok());

        // Pre-v72 data: exact duplicates of the same event, plus look-alikes that
        // differ in one key part and must survive.
        c.execute_batch(
            "INSERT INTO player_milking_log (character_name, server_name, other_player, direction, milked_at) VALUES
                 ('Zen','Dreva','Zen','self_milked','2026-10-13T01:14:16+00:00'),
                 ('Zen','Dreva','Zen','self_milked','2026-10-13T01:14:16+00:00'),
                 ('Zen','Dreva','Zen','self_milked','2026-10-13T01:14:17+00:00'),
                 ('Zen','Dreva','Reyetta','self_milked','2026-10-13T01:14:16+00:00'),
                 ('Alt','Dreva','Zen','self_milked','2026-10-13T01:14:16+00:00');",
        )
        .unwrap();

        migration_v72_milking_dedup(&c).unwrap();

        let total: i64 = c
            .query_row("SELECT COUNT(*) FROM player_milking_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            total, 4,
            "the byte-identical duplicate collapses, distinct keys stay"
        );

        // The index is what makes INSERT ... ON CONFLICT DO NOTHING dedup from now on.
        let idx: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_player_milking_event'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx, 1, "unique dedup index is installed");

        // Re-running the migration (fresh installs run every block once) is a no-op.
        migration_v72_milking_dedup(&c).unwrap();
        let after: i64 = c
            .query_row("SELECT COUNT(*) FROM player_milking_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(after, 4);
    }

    #[test]
    fn v73_adds_cooldown_unknown_defaulting_to_known() {
        let c = setup_legacy_milking_timers();
        // A pre-v73 row: no flag column, and the value it holds is the old
        // 59-minute guess — indistinguishable from a real stamp, so it is treated
        // as known (it ages out at the cow's next milk).
        c.execute(
            "INSERT INTO milking_timers VALUES ('Me','Alpha','Cookie','Serbule','2026-07-20T10:00:00+00:00')",
            rusqlite::params![],
        )
        .unwrap();

        migration_v73_milking_cooldown_unknown(&c).unwrap();

        let (flag, stamp): (i64, String) = c
            .query_row(
                "SELECT cooldown_unknown, last_milked_at FROM milking_timers WHERE cow_name = 'Cookie'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(flag, 0, "existing rows default to a known milk time");
        assert_eq!(stamp, "2026-07-20T10:00:00+00:00", "the stamp is untouched");
    }

    #[test]
    fn v79_collapses_tz_twins_keeping_file_offset_rows() {
        let c = crate::db::test_db::connection();
        // Same line twice: backfill stamp (file offset) + scan stamp
        // (settings at UTC default, 5h early). Plus a genuine distinct milking.
        c.execute_batch(
            "INSERT INTO player_milking_log
                (character_name, server_name, direction, other_player, milked_at)
             VALUES
               ('Me','Dreva','self_milked','Me','2026-10-17T02:49:52+00:00'),
               ('Me','Dreva','self_milked','Me','2026-10-16T21:49:52+00:00'),
               ('Me','Dreva','self_milked','Me','2026-10-17T03:00:06+00:00');",
        )
        .unwrap();
        // Fresh run would skip v79 (already at head); call the fn directly.
        migration_v79_milking_tz_twins_corrected(&c).unwrap();
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM player_milking_log WHERE direction = 'self_milked'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 2, "twin collapses, distinct milking survives");
        let kept: String = c
            .query_row(
                "SELECT milked_at FROM player_milking_log WHERE direction = 'self_milked' ORDER BY milked_at LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            kept, "2026-10-17T02:49:52+00:00",
            "file-offset row survives"
        );
    }
    #[test]
    fn run_migrations_is_idempotent_and_atomic() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn, None).unwrap();
        assert_eq!(
            crate::db::get_schema_version(&conn).unwrap(),
            116,
            "fresh DB migrates to the head version"
        );
        // run had left the version table unadvanced (or partially advanced),
        // the non-idempotent ALTER/CREATE blocks would re-run and error here.
        run_migrations(&conn, None).unwrap();
        assert_eq!(crate::db::get_schema_version(&conn).unwrap(), 116);
    }

    #[test]
    fn migration_v115_backfills_currency_quantity_history_from_snapshots() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO schema_migrations (version) VALUES (114);
             CREATE TABLE character_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TIMESTAMP NOT NULL
             );
             CREATE TABLE character_currencies (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                snapshot_id INTEGER NOT NULL,
                currency_key TEXT NOT NULL,
                amount INTEGER NOT NULL
             );
             INSERT INTO character_snapshots (id, character_name, server_name, snapshot_timestamp) VALUES
                (1, 'Zen', 'Dreva', '2026-10-26T12:00:00Z'),
                (2, 'Zen', 'Dreva', '2026-10-26 13:00:00');
             INSERT INTO character_currencies (snapshot_id, currency_key, amount) VALUES
                (1, 'GOLD', 1000),
                (1, 'FAEENERGY', 5),
                (2, 'GOLD', 1050),
                (2, 'FAEENERGY', 8);",
        )
        .unwrap();
        run_migrations(&c, None).unwrap();
        assert_eq!(crate::db::get_schema_version(&c).unwrap(), 116);
        let rows: Vec<(String, String, i64, i64, String)> = c
            .prepare(
                "SELECT timestamp, currency_key, amount, delta, source
                 FROM currency_quantity_history
                 WHERE character_name = 'Zen' AND server_name = 'Dreva'
                 ORDER BY currency_key, timestamp",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (
                    "2026-10-26 12:00:00".to_string(),
                    "FAEENERGY".to_string(),
                    5,
                    0,
                    "snapshot_import".to_string()
                ),
                (
                    "2026-10-26 13:00:00".to_string(),
                    "FAEENERGY".to_string(),
                    8,
                    3,
                    "snapshot_import".to_string()
                ),
                (
                    "2026-10-26 12:00:00".to_string(),
                    "GOLD".to_string(),
                    1000,
                    0,
                    "snapshot_import".to_string()
                ),
                (
                    "2026-10-26 13:00:00".to_string(),
                    "GOLD".to_string(),
                    1050,
                    50,
                    "snapshot_import".to_string()
                ),
            ]
        );
        // Re-running the migration function is idempotent over existing rows.
        migration_v115_currency_quantity_history(&c).unwrap();
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM currency_quantity_history", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 4);
    }

    #[test]
    fn v80_normalizes_t_shaped_currency_anchors() {
        let c = crate::db::test_db::connection();
        // Legacy writer shape: ISO with `Z` stripped, `T` intact. A same-day
        // post-export event must accrue (space ' ' < 'T' before the fix meant
        // the guard dropped it).
        c.execute_batch(
            "INSERT INTO currency_estimate (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('T','Dreva','GOLD',1000,'2026-10-26T12:00:00',0);",
        )
        .unwrap();
        // Fresh run would skip v80 (already at head); call the fn directly.
        migration_v80_currency_anchor_space_format(&c).unwrap();
        let anchor: String = c
            .query_row(
                "SELECT anchor_at FROM currency_estimate WHERE character_name = 'T'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            anchor, "2026-10-26 12:00:00",
            "T separator normalized to space"
        );
        // Idempotent: already-normalized rows untouched, re-run is a no-op.
        migration_v80_currency_anchor_space_format(&c).unwrap();
        let anchor2: String = c
            .query_row(
                "SELECT anchor_at FROM currency_estimate WHERE character_name = 'T'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(anchor2, "2026-10-26 12:00:00");
    }
    #[test]
    fn v81_backfills_detail_columns_from_stored_raw_json() {
        // Pre-v81 upgrade shape: snapshot rows exist WITHOUT the v81 columns
        // while raw_json still carries the keys. Build that state by hand
        // (v1 schema minus v81 columns), run the migration, and assert the
        // backfill replays raw_json into the new columns (fill-only).
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TIMESTAMP NOT NULL,
                raw_json TEXT
            );
            CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                value INTEGER,
                item_name TEXT NOT NULL
            );
            INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
            VALUES ('T','Dreva','2026-01-01 00:00:00','{\"Items\":[{\"TypeID\":1,\"StorageVault\":\"V\",\"StackSize\":1,\"Value\":1,\"Name\":\"W\",\"IsAugmented\":true,\"DyeCount\":2}]}');
            INSERT INTO character_snapshot_items (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, value, item_name)
            VALUES (1, 1, 'V', 0, 1, 1, 'W');",
        )
        .unwrap();
        migration_v81_snapshot_item_details(&c).unwrap();
        let (aug, dye): (Option<bool>, Option<i64>) = c
            .query_row(
                "SELECT is_augmented, dye_count FROM character_snapshot_items WHERE type_id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (aug, dye),
            (Some(true), Some(2)),
            "v81 must replay raw_json keys into new columns"
        );
    }
    #[test]
    fn v81_ordinal_survives_valueless_middle_entry() {
        // Valued, valueless, valued entries in one vault group: the third
        // entry's ordinal must be 2 (not 1) to match the duplicate-import
        // path, which consumes an ordinal for every file entry.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TIMESTAMP NOT NULL,
                raw_json TEXT
            );
            CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                value INTEGER,
                item_name TEXT NOT NULL
            );
            INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
            VALUES ('T','Dreva','2026-01-01 00:00:00','{\"Items\":[{\"TypeID\":1,\"StorageVault\":\"V\",\"StackSize\":1,\"Value\":1,\"Name\":\"A\",\"IsAugmented\":true},{\"TypeID\":1,\"StorageVault\":\"V\",\"StackSize\":1,\"Value\":1,\"Name\":\"B\"},{\"TypeID\":1,\"StorageVault\":\"V\",\"StackSize\":1,\"Value\":1,\"Name\":\"C\",\"DyeCount\":7}]}');
            INSERT INTO character_snapshot_items (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, value, item_name)
            VALUES (1, 1, 'V', 0, 1, 1, 'A'), (1, 1, 'V', 0, 1, 1, 'B'), (1, 1, 'V', 0, 1, 1, 'C');",
        )
        .unwrap();
        migration_v81_snapshot_item_details(&c).unwrap();
        let rows: Vec<(Option<bool>, Option<i64>)> = {
            let mut stmt = c
                .prepare("SELECT is_augmented, dye_count FROM character_snapshot_items ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            rows,
            vec![(Some(true), None), (None, None), (None, Some(7))],
            "Nth entry fills Nth row across valueless gaps"
        );
    }

    #[test]
    fn migration_v116_backfills_item_quantity_history_from_snapshots() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO schema_migrations (version) VALUES (115);
             CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TIMESTAMP NOT NULL,
                import_date TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                raw_json TEXT NOT NULL
             );
             CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                item_name TEXT NOT NULL
             );
             INSERT INTO character_item_snapshots (id, character_name, server_name, snapshot_timestamp, raw_json) VALUES
                (1, 'Zen', 'Dreva', '2026-10-26T12:00:00Z', '{}'),
                (2, 'Zen', 'Dreva', '2026-10-26 13:00:00', '{}');
             INSERT INTO character_snapshot_items (item_snapshot_id, type_id, is_in_inventory, stack_size, item_name) VALUES
                (1, 9, 1, 2, 'Sword'),
                (1, 9, 0, 3, 'Sword'),
                (1, 4, 0, 5, 'Potion'),
                (1, 7, 1, 1, 'Apple'),
                (2, 9, 1, 1, 'Sword'),
                (2, 4, 0, 4, 'Potion');",
        )
        .unwrap();
        run_migrations(&c, None).unwrap();
        assert_eq!(crate::db::get_schema_version(&c).unwrap(), 116);
        let rows: Vec<(String, String, i64, i64, i64, String)> = c
            .prepare(
                "SELECT timestamp, item_name, inventory_count, storage_count, total_count, snapshot_type
                 FROM item_quantity_history
                 WHERE character_name = 'Zen' AND server_name = 'Dreva'
                 ORDER BY timestamp, item_name",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (
                    "2026-10-26 12:00:00".to_string(),
                    "Apple".to_string(),
                    1,
                    0,
                    1,
                    "import".to_string()
                ),
                (
                    "2026-10-26 12:00:00".to_string(),
                    "Potion".to_string(),
                    0,
                    5,
                    5,
                    "import".to_string()
                ),
                (
                    "2026-10-26 12:00:00".to_string(),
                    "Sword".to_string(),
                    2,
                    3,
                    5,
                    "import".to_string()
                ),
                (
                    "2026-10-26 13:00:00".to_string(),
                    "Apple".to_string(),
                    0,
                    0,
                    0,
                    "import".to_string()
                ),
                (
                    "2026-10-26 13:00:00".to_string(),
                    "Potion".to_string(),
                    0,
                    4,
                    4,
                    "import".to_string()
                ),
                (
                    "2026-10-26 13:00:00".to_string(),
                    "Sword".to_string(),
                    1,
                    0,
                    1,
                    "import".to_string()
                ),
            ]
        );
    }

    #[test]
    fn migration_v116_marks_empty_snapshot_and_zero_fills_history() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO schema_migrations (version) VALUES (115);
             CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TIMESTAMP NOT NULL,
                import_date TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                raw_json TEXT NOT NULL
             );
             CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                item_name TEXT NOT NULL
             );
             INSERT INTO character_item_snapshots (id, character_name, server_name, snapshot_timestamp, raw_json) VALUES
                (1, 'Zen', 'Dreva', '2026-10-26T12:00:00Z', '{}'),
                (2, 'Zen', 'Dreva', '2026-10-26 13:00:00', '{}'),
                (3, 'Zen', 'Dreva', '2026-10-26 14:00:00', '{}');
             INSERT INTO character_snapshot_items (item_snapshot_id, type_id, is_in_inventory, stack_size, item_name) VALUES
                (1, 9, 1, 5, 'Sword'),
                (3, 9, 1, 2, 'Sword');",
        )
        .unwrap();
        run_migrations(&c, None).unwrap();
        let markers: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM item_quantity_history_snapshots WHERE character_name = 'Zen'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(markers, 3, "empty snapshot has a marker row");
        let at_empty: i64 = c
            .query_row(
                "SELECT COALESCE((SELECT total_count FROM item_quantity_history
                                  WHERE character_name='Zen' AND server_name='Dreva'
                                    AND item_name='Sword' AND timestamp='2026-10-26 13:00:00'), -1)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(at_empty, 0, "empty snapshot zero-fills previous positive");
    }

    #[test]
    fn migration_v82_purges_placeholder_rows() {
        // Proves the v82 chain wiring (full run_migrations, head must be
        // 116) plus the purge itself on the three aggregate source tables.
        let c = Connection::open_in_memory().unwrap();
        run_migrations(&c, None).unwrap();
        let head: i64 = c
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(head, 116, "migration chain head");
        c.execute_batch(
            "INSERT INTO game_state_currencies (character_name, server_name, currency_name, amount, last_confirmed_at) VALUES
                ('???', 'Dreva', 'Councils', 100, '2026-10-22'),
                ('Real', 'Dreva', 'Councils', 50, '2026-10-22');
             INSERT INTO game_state_inventory (character_name, server_name, instance_id, item_name, stack_size, last_confirmed_at) VALUES
                ('  ???  ', 'Dreva', 1, 'Sword', 1, '2026-10-22'),
                ('Real', 'Dreva', 1, 'Sword', 2, '2026-10-22');
             INSERT INTO game_state_skills (character_name, server_name, skill_id, skill_name, level, xp, last_confirmed_at) VALUES
                ('', 'Dreva', 1, 'Sword', 1, 10, '2026-10-22'),
                ('Real', 'Dreva', 1, 'Sword', 5, 100, '2026-10-22');",
        )
        .unwrap();
        migration_v82_purge_placeholder_characters(&c).unwrap();
        for table in [
            "game_state_currencies",
            "game_state_inventory",
            "game_state_skills",
        ] {
            let orphan: i64 = c
                .query_row(
                    &format!(
                        "SELECT COUNT(*) FROM {table} WHERE TRIM(character_name) IN ('', '???')"
                    ),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(orphan, 0, "{table} placeholder rows purged");
            let kept: i64 = c
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE character_name = 'Real'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(kept, 1, "{table} real rows survive");
        }
        // Idempotent: second run is a no-op over the survivor.
        migration_v82_purge_placeholder_characters(&c).unwrap();
        let kept: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM game_state_currencies WHERE character_name = 'Real'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1, "second run preserves real rows");
    }

    #[test]
    fn migration_v83_chain_head_and_divergent_clear() {
        // Chain wiring: full run_migrations head must be 116. The dispatch
        // above is the authority; keep this assertion in sync with it.
        // Repair: a divergent group (file 2 vs stored 1) gets its details NULLed
        // while an aligned group keeps its values.
        let c = Connection::open_in_memory().unwrap();
        run_migrations(&c, None).unwrap();
        let head: i64 = c
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(head, 116, "migration chain head");
        c.execute_batch(
            "INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
            VALUES ('T','Dreva','2026-01-01 00:00:00','{\"Items\":[
                {\"TypeID\":9,\"StorageVault\":\"V\",\"StackSize\":1,\"Value\":1,\"Name\":\"Twin\",\"IsAugmented\":true},
                {\"TypeID\":9,\"StorageVault\":\"V\",\"StackSize\":1,\"Value\":1,\"Name\":\"Twin\",\"IsAugmented\":false},
                {\"TypeID\":7,\"StorageVault\":\"W\",\"StackSize\":1,\"Value\":1,\"Name\":\"Solo\",\"IsAugmented\":true}
            ]}');
            INSERT INTO character_snapshot_items (item_snapshot_id, type_id, storage_vault, is_augmented, is_in_inventory, stack_size, value, item_name)
            VALUES (1, 9, 'V', 1, 0, 1, 1, 'Twin'),
                    (1, 7, 'W', 1, 0, 1, 1, 'Solo');",
        )
        .unwrap();
        migration_v83_clear_divergent_ordinal_details(&c).unwrap();
        let divergent: Option<bool> = c
            .query_row(
                "SELECT is_augmented FROM character_snapshot_items WHERE type_id = 9",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(divergent, None, "divergent group details cleared");
        let aligned: Option<bool> = c
            .query_row(
                "SELECT is_augmented FROM character_snapshot_items WHERE type_id = 7",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(aligned, Some(true), "aligned group keeps values");
        // Idempotent: second run is a no-op.
        migration_v83_clear_divergent_ordinal_details(&c).unwrap();
        let aligned2: Option<bool> = c
            .query_row(
                "SELECT is_augmented FROM character_snapshot_items WHERE type_id = 7",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(aligned2, Some(true), "second run preserves aligned values");
    }

    #[test]
    fn migration_v85_drops_dead_vendor_prices() {
        // v1 baseline created the table, nothing ever wrote to or read from
        // it — v85 drops it and its two indices. Idempotent on DBs where it
        // is already gone.
        let c = crate::db::test_db::connection();
        for name in [
            "vendor_prices",
            "idx_vendor_prices_item",
            "idx_vendor_prices_npc",
        ] {
            let n: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
                    rusqlite::params![name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "{name} should be gone after v85");
        }
    }

    #[test]
    fn migration_v86_drops_dead_stall_price_observations() {
        // v68 created the table for the OCR capture surface, batch-1 stripped
        // every writer/reader — v86 drops it and its three indices.
        // Idempotent on DBs where it is already gone.
        let c = crate::db::test_db::connection();
        for name in [
            "stall_price_observations",
            "idx_spo_item",
            "idx_spo_observed",
            "idx_spo_stall",
        ] {
            let n: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
                    rusqlite::params![name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "{name} should be gone after v86");
        }
    }
    #[test]
    fn migration_v87_reclassifies_legacy_hire_rows() {
        // Pre-hired-era rows landed as `unknown` with empty `player` and
        // NULL `price_total`; the UNIQUE key excludes `action`, so rescan
        // never fixes them. v87 backfills all three columns from
        // `raw_message`; re-run is a no-op.
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO stall_events
                (event_timestamp, event_at, log_timestamp, log_title,
                 action, player, owner, item, quantity,
                 price_unit, price_total, raw_message, entry_index)
             VALUES
                ('2026-01-01T00:00:00', NULL, 'ts', 'title',
                 'unknown', '', 'Deradon', NULL, 1,
                 NULL, NULL, 'Deradon paid 5000 Councils to hire a stall for 24 hours', 0),
                ('2026-01-02T00:00:00', NULL, 'ts', 'title',
                 'unknown', 'MrBonq', 'MrBonq', 'Nice Saddle', 1,
                 4000.0, 4000, 'MrBonq bought Nice Saddle at a cost of 4000 per 1 = 4000', 0);",
        )
        .unwrap();
        migration_v87_reclassify_hire_events(&c).unwrap();
        let (action, player, price): (String, String, Option<i64>) = c
            .query_row(
                "SELECT action, player, price_total FROM stall_events
                 WHERE raw_message LIKE 'Deradon paid %'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(action, "hired", "legacy hire row should flip to hired");
        assert_eq!(player, "Deradon", "player backfilled from raw_message");
        assert_eq!(price, Some(5000), "fee backfilled from raw_message");
        let (kept_action, kept_item, kept_price): (String, Option<String>, Option<i64>) = c
            .query_row(
                "SELECT action, item, price_total FROM stall_events WHERE player = 'MrBonq'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(kept_action, "unknown", "non-hire row must stay unknown");
        assert_eq!(kept_item.as_deref(), Some("Nice Saddle"), "item preserved");
        assert_eq!(kept_price, Some(4000), "price preserved");
        // Idempotent: second run changes nothing.
        migration_v87_reclassify_hire_events(&c).unwrap();
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM stall_events WHERE action = 'hired'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "re-run must not duplicate or widen");
    }
    #[test]
    fn migration_v88_stamps_hire_owner() {
        // Pre-owner-era hire rows carry `owner IS NULL`, and legacy imports
        // could stamp the wrong active character — both hide the fee under
        // the wrong label (or none) in owner-scoped queries. v88 stamps
        // `owner = player` (you can only hire your own stall); non-hire
        // NULL-owner rows stay untouched; re-run is a no-op.
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO stall_events
                (event_timestamp, event_at, log_timestamp, log_title,
                 action, player, owner, item, quantity,
                 price_unit, price_total, raw_message, entry_index)
             VALUES
                ('2026-01-01T00:00:00', NULL, 'ts', 'title',
                 'hired', 'Deradon', NULL, NULL, 1,
                 NULL, 5000, 'Deradon paid 5000 Councils to hire a stall for 24 hours', 0),
                ('2026-01-02T00:00:00', NULL, 'ts', 'title',
                 'hired', 'MrBonq', 'SomebodyElse', NULL, 1,
                 NULL, 5000, 'MrBonq paid 5000 Councils to hire a stall for 24 hours', 0),
                ('2026-01-03T00:00:00', NULL, 'ts', 'title',
                 'bought', 'MrBonq', NULL, 'Nice Saddle', 1,
                 4000.0, 4000, 'MrBonq bought Nice Saddle at a cost of 4000 per 1 = 4000', 0);",
        )
        .unwrap();
        migration_v88_stamp_hire_owner(&c).unwrap();
        let owner: Option<String> = c
            .query_row(
                "SELECT owner FROM stall_events
                 WHERE raw_message LIKE 'Deradon paid %'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            owner.as_deref(),
            Some("Deradon"),
            "hire row gains its owner"
        );
        let kept: Option<String> = c
            .query_row(
                "SELECT owner FROM stall_events
                 WHERE raw_message LIKE 'MrBonq paid %'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            kept.as_deref(),
            Some("MrBonq"),
            "mismatched hire owner repaired to player"
        );
        let bought: Option<String> = c
            .query_row(
                "SELECT owner FROM stall_events WHERE action = 'bought'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bought, None, "non-hire NULL-owner row stays NULL");
        // Idempotent: second run changes nothing.
        migration_v88_stamp_hire_owner(&c).unwrap();
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM stall_events WHERE owner IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "re-run must not stamp anything new");
    }

    #[test]
    fn migration_v89_collapses_reingest_dupes() {
        // Fullest-witness rule per (event_timestamp, raw_message) group: keep
        // the fullest batch's rows (ties -> newest batch), delete the rest.
        // Full overlap (1v1 tie -> newest wins); partial overlap (2v1 keeps
        // the earlier fuller batch wholesale — quantities identical either
        // way, only provenance differs); same-batch genuine repeats stay.
        // Re-run deletes nothing (every group holds one batch).
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO stall_events
                (event_timestamp, event_at, log_timestamp, log_title,
                 action, player, owner, item, quantity,
                 price_unit, price_total, raw_message, entry_index, ignored)
             VALUES
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '23:22:02', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon removed Kilderkin from shop', 14, 1),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'removed', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon removed Kilderkin from shop', 12, 0),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '23:22:02', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Old Tunic', 1,
                 NULL, NULL, 'Deradon removed Old Tunic from shop', 15, 0),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '23:22:02', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Old Tunic', 1,
                 NULL, NULL, 'Deradon removed Old Tunic from shop', 16, 0),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'removed', 'Deradon', 'Deradon', 'Old Tunic', 1,
                 NULL, NULL, 'Deradon removed Old Tunic from shop', 13, 0),
                ('Fri Jul 17 13:56', '2026-07-17 13:56:00', '23:49:59', 'Shop Logs From 2 Days Ago',
                 'bought', 'Deradon', 'Deradon', 'Ruined Metal Flask', 1,
                 130.0, 130, 'Deradon bought Ruined Metal Flask at a cost of 130 per 1 = 130', 3, 0),
                ('Fri Jul 17 13:56', '2026-07-17 13:56:00', '23:49:59', 'Shop Logs From 2 Days Ago',
                 'bought', 'Deradon', 'Deradon', 'Ruined Metal Flask', 1,
                 130.0, 130, 'Deradon bought Ruined Metal Flask at a cost of 130 per 1 = 130', 4, 0);",
        )
        .unwrap();
        // v89 already ran when the template was built with no dupes present;
        // invoke the function directly against the seeded dupes.
        migration_v89_collapse_stall_reingest_dupes(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 5, "tie collapses, fuller batch kept, repeats stay");
        let (title, idx, muted): (String, i64, i64) = c
            .query_row(
                "SELECT log_title, entry_index, ignored FROM stall_events
                 WHERE raw_message = 'Deradon removed Kilderkin from shop'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(title, "Imported", "tie goes to the newest batch");
        assert_eq!(idx, 12, "newest batch index survives");
        assert_eq!(muted, 1, "muted loser's flag carries onto the witness");
        // Partial overlap: the earlier FULLER batch (2 rows) is the witness.
        let tunic: Vec<(String, i64)> = c
            .prepare(
                "SELECT log_title, entry_index FROM stall_events
                 WHERE raw_message = 'Deradon removed Old Tunic from shop'
                 ORDER BY entry_index",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            tunic,
            vec![
                ("Today's Shop Logs".to_string(), 15),
                ("Today's Shop Logs".to_string(), 16),
            ],
            "fuller batch kept wholesale"
        );
        // Idempotent: second run deletes nothing.
        migration_v89_collapse_stall_reingest_dupes(&c).unwrap();
        let n2: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n2, 5, "re-run must delete nothing");
    }

    #[test]
    fn migration_v89_collapses_legacy_import_dupes() {
        // Legacy imports share one batch key (`Imported`/`imported`): two
        // overlapping legacy files hold the same line at different indexes,
        // which the witness GROUP BY keeps as if genuine repeats. The legacy
        // pass collapses those for inventory-ledger actions only (fullest
        // call's count, newest ids first, no mute carry) while identical
        // same-minute sales (`bought`) are retained — ambiguous multiplicity
        // must never delete revenue — and genuine same-file repeats (one
        // `created_at`) survive. The Kilderkin triple below is the 2+1
        // shape: the first import genuinely holds two same-minute adds
        // (idx 5+6), the overlapping second import holds one (idx 7) — the
        // keeper must keep 2 (newest ids: 6+7), not the latest call alone.
        // The Bone Meal pair shares one import and stays.
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO stall_events
                (event_timestamp, event_at, log_timestamp, log_title,
                 action, player, owner, item, quantity,
                 price_unit, price_total, raw_message, entry_index, ignored,
                 created_at)
             VALUES
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon added Kilderkin to shop', 5, 1,
                 '2026-06-28 22:18:46'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon added Kilderkin to shop', 6, 0,
                 '2026-06-28 22:18:46'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon added Kilderkin to shop', 7, 0,
                 '2026-07-12 23:44:20'),
                ('Mon Jun 22 22:31', '2026-06-22 22:31:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Bone Meal', 100,
                 NULL, NULL, 'Deradon added Bone Meal x100 to shop', 27, 0,
                 '2026-06-28 22:18:46'),
                ('Mon Jun 22 22:31', '2026-06-22 22:31:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Bone Meal', 100,
                 NULL, NULL, 'Deradon added Bone Meal x100 to shop', 29, 0,
                 '2026-06-28 22:18:46'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Bulk Twine', 5,
                 NULL, NULL, 'Deradon added Bulk Twine x5 to shop', 9, 0,
                 '2026-06-28 22:18:46'),
                ('Mon Apr 20 08:56', '2026-04-20 08:56:00', 'imported', 'Imported',
                 'added', 'Deradon', 'Deradon', 'Bulk Twine', 3,
                 NULL, NULL, 'Deradon added Bulk Twine x3 to shop', 10, 0,
                 '2026-06-28 22:18:46'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'bought', 'MrBonq', 'Deradon', 'Quality Reins', 1,
                 4500.0, 4500, 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500', 11, 0,
                 '2026-06-28 22:18:46'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'bought', 'MrBonq', 'Deradon', 'Quality Reins', 1,
                 4500.0, 4500, 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500', 12, 0,
                 '2026-06-28 22:18:46');",
        )
        .unwrap();
        // v89 already ran when the template was built with no dupes present;
        // invoke the function directly against the seeded dupes.
        migration_v89_collapse_stall_reingest_dupes(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            n, 8,
            "2+1 overlap keeps fullest count 2; same-file repeats + sales + distinct lines stay"
        );
        let kild: Vec<(i64, i64)> = c
            .prepare(
                "SELECT entry_index, ignored FROM stall_events
                 WHERE raw_message = 'Deradon added Kilderkin to shop'
                 ORDER BY entry_index",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            kild,
            vec![(6, 0), (7, 0)],
            "fullest count kept newest-first, no mute carry"
        );
        // Identical same-minute sales are ambiguous multiplicity: retained,
        // never collapsed (deleting one understates Revenue irreversibly).
        let sales: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM stall_events
                 WHERE raw_message = 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sales, 2, "identical legacy sales both survive");
        let meal: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM stall_events
                 WHERE raw_message = 'Deradon added Bone Meal x100 to shop'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(meal, 2, "genuine same-file repeats survive v89");
        // Re-run deletes nothing.
        migration_v89_collapse_stall_reingest_dupes(&c).unwrap();
        let n2: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n2, 8, "re-run must delete nothing");
    }
    #[test]
    fn migration_v89_keeps_cross_owner_sales() {
        // Owner scoping: the same buyer line in two alts' stalls is two real
        // sales, not a re-ingest. The witness partition includes the owner,
        // so each alt keeps its own row (NULL-safe via COALESCE).
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO stall_events
                (event_timestamp, event_at, log_timestamp, log_title,
                 action, player, owner, item, quantity,
                 price_unit, price_total, raw_message, entry_index)
             VALUES
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '23:22:02', 'Today''s Shop Logs',
                 'bought', 'MrBonq', 'Deradon', 'Quality Reins', 1,
                 4500.0, 4500, 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500', 14),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', 'imported', 'Imported',
                 'bought', 'MrBonq', 'Alvida', 'Quality Reins', 1,
                 4500.0, 4500, 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500', 12);",
        )
        .unwrap();
        migration_v89_collapse_stall_reingest_dupes(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2, "each alt keeps its own sale");
    }

    #[test]
    fn migration_v90_collapses_nonlegacy_same_batch_dupes() {
        // F1 follow-up: same-batch dupes under a watcher batch key (file
        // stem, NOT the legacy `Imported`/`imported` constant) survive v89's
        // legacy pass. v90 collapses those for ledger actions only (newest
        // id, no mute carry) while identical same-minute sales stay — and a
        // legacy-constant dupe is left for v89's own pass, never v90.
        // D round 2: the collapse fires only across 2+ ingest calls
        // (`created_at`): the `added` pair below spans two calls, the
        // same-call `removed` pair (one `created_at`, distinct indexes —
        // the live 4x-Pumpkin-Turret shape) is a genuine repeat and stays.
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO stall_events
                (event_timestamp, event_at, log_timestamp, log_title,
                 action, player, owner, item, quantity,
                 price_unit, price_total, raw_message, entry_index, ignored,
                 created_at)
             VALUES
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'added', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon added Kilderkin to shop', 5, 1,
                 '2026-04-20 22:01:11'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'added', 'Deradon', 'Deradon', 'Kilderkin', 1,
                 NULL, NULL, 'Deradon added Kilderkin to shop', 7, 0,
                 '2026-04-20 22:05:00'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Old Tunic', 1,
                 NULL, NULL, 'Deradon removed Old Tunic from shop', 15, 0,
                 '2026-04-20 22:01:11'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Old Tunic', 1,
                 NULL, NULL, 'Deradon removed Old Tunic from shop', 16, 0,
                 '2026-04-20 22:01:11'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Bulk Twine', 5,
                 NULL, NULL, 'Deradon removed Bulk Twine from shop', 14, 0,
                 '2026-04-20 22:01:11'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Bulk Twine', 5,
                 NULL, NULL, 'Deradon removed Bulk Twine from shop', 15, 0,
                 '2026-04-20 22:01:11'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:10:00', 'Today''s Shop Logs',
                 'removed', 'Deradon', 'Deradon', 'Bulk Twine', 5,
                 NULL, NULL, 'Deradon removed Bulk Twine from shop', 13, 0,
                 '2026-04-20 22:10:00'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'bought', 'MrBonq', 'Deradon', 'Quality Reins', 1,
                 4500.0, 4500, 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500', 11, 0,
                 '2026-04-20 22:01:11'),
                ('Mon Apr 20 08:55', '2026-04-20 08:55:00', '22:01:11', 'Today''s Shop Logs',
                 'bought', 'MrBonq', 'Deradon', 'Quality Reins', 1,
                 4500.0, 4500, 'MrBonq bought Quality Reins at a cost of 4500 per 1 = 4500', 12, 0,
                 '2026-04-20 22:01:11');",
        )
        .unwrap();
        // v89 already ran when the template was built with no dupes present;
        // invoke v90 directly against the seeded dupes.
        migration_v90_collapse_stall_same_batch_dupes(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .expect("count");
        assert_eq!(
            n, 8,
            "multi-row call collapses to keep_n, 1+1 overlap stays, repeats + sales stay"
        );
        // 1+1 overlap (each call holds one row): no call proves multiplicity,
        // so the pair stays — fail-closed residual, recount-fixable.
        let kild: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM stall_events
                 WHERE raw_message = 'Deradon added Kilderkin to shop'",
                [],
                |r| r.get(0),
            )
            .expect("count");
        assert_eq!(kild, 2, "1+1 cross-call overlap stays (no multi-row call)");
        let repeats: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM stall_events
                 WHERE raw_message = 'Deradon removed Old Tunic from shop'",
                [],
                |r| r.get(0),
            )
            .expect("count");
        assert_eq!(repeats, 2, "genuine same-call repeats survive v90");
        // C gate Major 1: latest call collided on the old index (14/15 then
        // 13/14 — idx 14's INSERT OR IGNORE dropped), so the newest call
        // holds ONE row while the line truly holds TWO. keep_n = 2: the
        // latest row plus the newest old row survive, never the latest alone.
        let twine: Vec<i64> = c
            .prepare(
                "SELECT entry_index FROM stall_events
                 WHERE raw_message = 'Deradon removed Bulk Twine from shop'
                 ORDER BY entry_index",
            )
            .expect("prepare")
            .query_map([], |r| r.get(0))
            .expect("map")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect");
        assert_eq!(
            twine,
            vec![13, 15],
            "collided latest call keeps count at two"
        );
        // Re-run deletes nothing.
        migration_v90_collapse_stall_same_batch_dupes(&c).unwrap();
        let n2: i64 = c
            .query_row("SELECT COUNT(*) FROM stall_events", [], |r| r.get(0))
            .expect("count");
        assert_eq!(n2, 8, "re-run must delete nothing");
    }

    #[test]
    fn migration_v84_creates_baseline_table() {
        // Shape: one row per (owner, item), upsert key + owner index.
        let c = crate::db::test_db::connection();
        c.execute(
            "INSERT INTO stall_inventory_baseline (owner, item, quantity, price_unit, note)
             VALUES ('Deradon', 'Quality Reins', 5, 4500.0, 'counted')",
            rusqlite::params![],
        )
        .unwrap();
        let (qty, price): (i64, Option<f64>) = c
            .query_row(
                "SELECT quantity, price_unit FROM stall_inventory_baseline
                 WHERE owner = 'Deradon' AND item = 'Quality Reins'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((qty, price), (5, Some(4500.0)));
        // UNIQUE(owner, item): second insert for the same pair fails.
        assert!(c
            .execute(
                "INSERT INTO stall_inventory_baseline (owner, item, quantity) VALUES ('Deradon', 'Quality Reins', 1)",
                [],
            )
            .is_err());
    }
    #[test]
    fn migration_v82_clears_placeholder_children_before_parents() {
        // Guards the ordering fix: the parent rows live only in the
        // dedicated block, so the child ids resolve before the parents go.
        // FKs are OFF on this in-memory fixture (no PRAGMA foreign_keys=ON), so an
        // early parent delete would orphan the children — no CASCADE rescue.
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO character_snapshots (character_name, server_name, snapshot_timestamp, race, raw_json) VALUES
                ('???', 'Dreva', '2026-10-22T12:00:00Z', 'error', '{}'),
                ('Real', 'Dreva', '2026-10-22T12:00:00Z', 'Human', '{}');
             INSERT INTO character_skill_levels (snapshot_id, skill_name, level) VALUES
                (1, 'Sword', 1),
                (2, 'Sword', 5);
             INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json) VALUES
                ('???', 'Dreva', '2026-10-22T12:00:00Z', '{}'),
                ('Real', 'Dreva', '2026-10-22T12:00:00Z', '{}');
             INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name) VALUES
                (1, 9, 1, 'Phantom'),
                (2, 9, 1, 'Kept');",
        )
        .unwrap();
        migration_v82_purge_placeholder_characters(&c).unwrap();
        for table in [
            "character_snapshots",
            "character_skill_levels",
            "character_item_snapshots",
            "character_snapshot_items",
        ] {
            let count: i64 = c
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 1, "{table} keeps only the Real row");
        }
        let kept: String = c
            .query_row("SELECT item_name FROM character_snapshot_items", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(kept, "Kept", "surviving child belongs to the Real parent");
    }

    #[test]
    fn migration_v91_vip_json_logging_batch() {
        // Minimal fixtures: only the favor table exists (no ledger, no
        // snapshots) — the guarded arms skip, the events table still lands,
        // and the stale integral zeroes.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE game_state_favor (
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                npc_key TEXT NOT NULL,
                cumulative_delta REAL NOT NULL DEFAULT 0
            );
            INSERT INTO game_state_favor VALUES ('Alice', 'Dreva', 'NPC_Elune', 999.0);",
        )
        .unwrap();
        migration_v91_vip_json_logging(&c).unwrap();
        let events: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'favor_events')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(events);
        let zeroed: f64 = c
            .query_row("SELECT cumulative_delta FROM game_state_favor", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(zeroed, 0.0);
    }

    #[test]
    fn migration_v91_backfills_gifts_this_week_fill_only() {
        // Pre-V91 shape: the favor table has no gifts column; the snapshots
        // table carries the raw JSON. The migration must fill present keys,
        // leave absent keys and unlisted NPCs NULL, and never overwrite a
        // cell that already holds a value.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                raw_json TEXT NOT NULL
            );
            INSERT INTO character_snapshots (raw_json) VALUES
                ('{\"NPCs\":{\"Elune\":{\"GiftsThisWeek\":5},\"Raina\":{}}}'),
                ('not-json'),
                ('{\"NPCs\":{}}');
            CREATE TABLE character_npc_favor (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                snapshot_id INTEGER NOT NULL,
                npc_key TEXT NOT NULL
            );
            INSERT INTO character_npc_favor (snapshot_id, npc_key) VALUES
                (1, 'Elune'), (1, 'Raina'), (1, 'Bendith'),
                (2, 'Elune'), (3, 'Elune');",
        )
        .unwrap();
        migration_v91_vip_json_logging(&c).unwrap();
        let gifts = |snapshot: i64, npc: &str| -> Option<i64> {
            c.query_row(
                "SELECT gifts_this_week FROM character_npc_favor
                 WHERE snapshot_id = ?1 AND npc_key = ?2",
                rusqlite::params![snapshot, npc],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(gifts(1, "Elune"), Some(5));
        assert_eq!(gifts(1, "Raina"), None);
        assert_eq!(gifts(1, "Bendith"), None);
        assert_eq!(gifts(2, "Elune"), None);
        assert_eq!(gifts(3, "Elune"), None);
        // Fill-only: a later value is never overwritten by a re-run.
        c.execute(
            "UPDATE character_npc_favor SET gifts_this_week = 9
             WHERE snapshot_id = 1 AND npc_key = 'Elune'",
            rusqlite::params![],
        )
        .unwrap();
        backfill_gifts_this_week(&c).unwrap();
        assert_eq!(gifts(1, "Elune"), Some(9));
    }
    #[test]
    fn v93_collapses_null_sender_dupes_and_hardens_key() {
        // Pre-v93 shape: plain UNIQUE key that never fires on NULL sender.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE chat_messages (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 timestamp TIMESTAMP NOT NULL,
                 channel TEXT,
                 sender TEXT,
                 message TEXT NOT NULL,
                 is_system BOOLEAN NOT NULL DEFAULT 0,
                 log_file TEXT NOT NULL,
                 from_player BOOLEAN DEFAULT NULL,
                 created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             CREATE UNIQUE INDEX idx_chat_messages_unique
                 ON chat_messages(timestamp, channel, sender, message);",
        )
        .unwrap();
        // Two rescans' worth of sender-less rows (JSON event + Status line +
        // a non-channeled system line, which stores NULL channel too), one
        // sender-bearing control, and a genuine same-second repeat of a
        // *different* message (must survive — the key compares the body).
        c.execute_batch(
            "INSERT INTO chat_messages (timestamp, channel, sender, message, is_system, log_file)
             VALUES ('2026-11-22 15:23:16', 'JSON:Tip', NULL, '{\"a\":1}', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', 'JSON:Tip', NULL, '{\"a\":1}', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', 'Status', NULL, 'You gain 10 XP.', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', 'Status', NULL, 'You gain 10 XP.', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', 'Status', NULL, 'You gain 11 XP.', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', NULL, NULL, 'You enter the Casino.', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', NULL, NULL, 'You enter the Casino.', 1, 'Chat-26-11-22.log'),
                    ('2026-11-22 15:23:16', 'NPC Chatter', 'Kuzavek', 'Corrrak wins!', 0, 'Chat-26-11-22.log');",
        )
        .unwrap();
        migration_v93_chat_null_sender_dedup(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM chat_messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            n, 5,
            "each dupe group collapses to one row; distinct rows stay"
        );
        // The hardened key holds going forward: re-inserting the same
        // sender-less line is a no-op.
        let dupes = c
            .execute(
                "INSERT OR IGNORE INTO chat_messages (timestamp, channel, sender, message, is_system, log_file)
                 VALUES ('2026-11-22 15:23:16', 'JSON:Tip', NULL, '{\"a\":1}', 1, 'Chat-26-11-22.log')",
                [],
            )
            .unwrap();
        assert_eq!(dupes, 0, "hardened key must ignore the rescan row");
    }
    #[test]
    fn v94_backfills_loot_receipt_ts_and_pins_orphans() {
        // Pre-v94 shape: no receipt_ts column on the loot table.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE enemy_kills (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 enemy_name TEXT NOT NULL,
                 enemy_entity_id TEXT NOT NULL,
                 killing_ability TEXT NOT NULL,
                 killed_at TEXT NOT NULL,
                 character_name TEXT,
                 server_name TEXT
             );
             CREATE TABLE enemy_kill_loot (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 kill_id INTEGER NOT NULL,
                 item_name TEXT NOT NULL,
                 quantity INTEGER NOT NULL DEFAULT 1
             );
             CREATE TABLE item_transactions (
                 timestamp TEXT NOT NULL,
                 character_name TEXT,
                 server_name TEXT,
                 item_name TEXT NOT NULL,
                 quantity INTEGER NOT NULL,
                 from_entity_id INTEGER
             );
             INSERT INTO enemy_kills (enemy_name, enemy_entity_id, killing_ability, killed_at, character_name, server_name)
             VALUES ('City Slime', '42', 'Claw', '2026-11-17 12:00:00', 'T', 'Dreva');
             INSERT INTO enemy_kill_loot (kill_id, item_name, quantity)
             VALUES (1, 'Salad', 2), (1, 'Bone', 1);
             -- Two same-item receipts: backfill takes the earliest. The Bone
             -- row has no receipt (pruned ledger) and pins to the kill time.
             -- The 11:00 row predates the kill and must not match.
             INSERT INTO item_transactions (timestamp, character_name, server_name, item_name, quantity, from_entity_id)
             VALUES ('2026-11-17 12:05:00', 'T', 'Dreva', 'Salad', 2, 42),
                    ('2026-11-17 12:01:00', 'T', 'Dreva', 'Salad', 2, 42),
                    ('2026-11-17 11:00:00', 'T', 'Dreva', 'Salad', 2, 42);",
        )
        .unwrap();
        migration_v94_kill_loot_receipt_identity(&c).unwrap();
        let ts = |item: &str| -> Option<String> {
            c.query_row(
                "SELECT receipt_ts FROM enemy_kill_loot WHERE item_name = ?1",
                [item],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            ts("Salad").as_deref(),
            Some("2026-11-17 12:01:00"),
            "earliest in-window receipt wins"
        );
        assert_eq!(
            ts("Bone").as_deref(),
            Some("2026-11-17 12:00:00"),
            "receipt-less row pins to the kill time"
        );
        let indexed: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'idx_kill_loot_receipt')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(indexed, "receipt-identity index must land");
    }

    #[test]
    fn v95_drops_dead_schema_and_keeps_live_neighbors() {
        // Realistic v94 shape: v27 already dropped `survey_session_stats`
        // (with it `import_id` + its index); the dead tables linger.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE chat_log_files (id INTEGER PRIMARY KEY, file_date TEXT);
             CREATE INDEX idx_chat_log_files_date ON chat_log_files(file_date DESC);
             CREATE TABLE survey_data_imports (id INTEGER PRIMARY KEY AUTOINCREMENT, label TEXT NOT NULL);
             CREATE TABLE log_file_positions (file_path TEXT, file_type TEXT);
             CREATE TABLE event_log (id INTEGER PRIMARY KEY, event_type TEXT);",
        )
        .unwrap();
        migration_v95_drop_dead_schema(&c).unwrap();
        let gone = |kind: &str, name: &str| -> bool {
            c.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
                [kind, name],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(
            gone("table", "chat_log_files"),
            "legacy chat file tracking must go"
        );
        assert!(
            gone("index", "idx_chat_log_files_date"),
            "orphan chat index must go"
        );
        assert!(
            gone("table", "survey_data_imports"),
            "never-built import tracking must go"
        );
        assert!(
            !gone("table", "log_file_positions"),
            "replacement file tracking must stay"
        );
        assert!(
            !gone("table", "event_log"),
            "event_log (get_recent_events reads it) must stay"
        );
        // Idempotent: second run is a no-op.
        migration_v95_drop_dead_schema(&c).unwrap();
        // Pre-v27 shape (session table with import_id still present) must
        // not error: v27 owns that table's lifecycle, so v95 leaves it.
        c.execute_batch(
            "CREATE TABLE survey_session_stats (id INTEGER PRIMARY KEY, import_id INTEGER REFERENCES survey_data_imports(id) ON DELETE CASCADE);
             CREATE INDEX idx_survey_session_stats_import ON survey_session_stats(import_id);",
        )
        .unwrap();
        migration_v95_drop_dead_schema(&c).unwrap();
        assert!(
            !gone("table", "survey_session_stats"),
            "v27-owned table must be left alone"
        );
    }

    #[test]
    fn v96_adds_nullable_source_line_id_with_legacy_nulls() {
        // Minimal ledger shape: the guard's new column must land nullable
        // TEXT with no backfill, so pre-identity rows stay NULL (legacy
        // match-any collapse) and fresh writes can carry a "file:offset" id.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 timestamp TEXT NOT NULL,
                 item_name TEXT NOT NULL,
                 quantity INTEGER NOT NULL
             );
             INSERT INTO item_transactions (timestamp, item_name, quantity)
             VALUES ('2026-11-17 12:01:00', 'Salad', 2);",
        )
        .unwrap();
        migration_v96_item_ledger_source_line(&c).unwrap();
        let (coltype, nullable): (String, bool) = c
            .query_row(
                "SELECT type, \"notnull\" = 0 FROM pragma_table_info('item_transactions')
                   WHERE name = 'source_line_id'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            coltype, "TEXT",
            "source_line_id must land TEXT (file:offset)"
        );
        assert!(nullable, "source_line_id must land nullable");
        let legacy: Option<String> = c
            .query_row("SELECT source_line_id FROM item_transactions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            legacy, None,
            "pre-identity rows stay NULL (legacy collapse)"
        );
        c.execute(
            "INSERT INTO item_transactions (timestamp, item_name, quantity, source_line_id)
             VALUES ('2026-11-17 12:01:00', 'Salad', 2, 'Chat.log:42')",
            rusqlite::params![],
        )
        .unwrap();
        let carried: String = c
            .query_row(
                "SELECT source_line_id FROM item_transactions WHERE id = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(carried, "Chat.log:42", "fresh writes carry the line id");
        // Absent ledger (minimal fixtures) stays a no-op.
        let bare = Connection::open_in_memory().unwrap();
        migration_v96_item_ledger_source_line(&bare).unwrap();
    }

    #[test]
    fn v97_favor_events_gains_source_line_id_with_coalesce_key() {
        // Old-shape table (v91 CREATE): the rebuild must carry every row,
        // land a nullable TEXT column, keep legacy NULLs, and enforce the
        // per-occurrence key — a stamped twin inserts (proving the old PK
        // is gone) while NULL replays and same-id replays still collapse.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE favor_events (
                 character_name TEXT NOT NULL,
                 server_name TEXT NOT NULL,
                 npc_key TEXT NOT NULL,
                 timestamp TEXT NOT NULL,
                 delta REAL NOT NULL,
                 PRIMARY KEY (character_name, server_name, npc_key, timestamp, delta)
             );
             INSERT INTO favor_events (character_name, server_name, npc_key, timestamp, delta)
             VALUES ('Alice', 'Dreva', 'NPC_Elune', '2026-11-17 08:32:34', 18.06948);",
        )
        .unwrap();
        migration_v97_favor_source_line(&c).unwrap();
        let (coltype, nullable): (String, bool) = c
            .query_row(
                "SELECT type, \"notnull\" = 0 FROM pragma_table_info('favor_events')
                   WHERE name = 'source_line_id'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            coltype, "TEXT",
            "source_line_id must land TEXT (file:offset)"
        );
        assert!(nullable, "source_line_id must land nullable");
        let legacy: Option<String> = c
            .query_row("SELECT source_line_id FROM favor_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            legacy, None,
            "pre-identity rows stay NULL (legacy collapse)"
        );
        // Legacy NULL replay collapses under the COALESCE key ...
        c.execute(
            "INSERT OR IGNORE INTO favor_events
                (character_name, server_name, npc_key, timestamp, delta, source_line_id)
             VALUES ('Alice', 'Dreva', 'NPC_Elune', '2026-11-17 08:32:34', 18.06948, NULL)",
            rusqlite::params![],
        )
        .unwrap();
        // ... a stamped twin inserts, and its own replay collapses.
        c.execute(
            "INSERT OR IGNORE INTO favor_events
                (character_name, server_name, npc_key, timestamp, delta, source_line_id)
             VALUES ('Alice', 'Dreva', 'NPC_Elune', '2026-11-17 08:32:34', 18.06948, 'Chat.log:200')",
            rusqlite::params![],
        )
        .unwrap();
        c.execute(
            "INSERT OR IGNORE INTO favor_events
                (character_name, server_name, npc_key, timestamp, delta, source_line_id)
             VALUES ('Alice', 'Dreva', 'NPC_Elune', '2026-11-17 08:32:34', 18.06948, 'Chat.log:200')",
            rusqlite::params![],
        )
        .unwrap();
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM favor_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2, "NULL legacy + one stamped twin; replays collapse");
        // Absent table (minimal fixtures) stays a no-op.
        let bare = Connection::open_in_memory().unwrap();
        migration_v97_favor_source_line(&bare).unwrap();
    }

    #[test]
    fn v98_normalizes_t_family_leaves_space_and_time_only_and_repairs_order() {
        // Census shapes: T-family with fraction+offset, plain space, bare-T,
        // Zulu, time-only legacy, and NULL event bounds.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE words_of_power (id INTEGER PRIMARY KEY, discovered_at TEXT NOT NULL);
             CREATE TABLE garden_almanac_history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 crop_name TEXT NOT NULL,
                 captured_at TEXT NOT NULL,
                 event_start TEXT
             );
             CREATE TABLE enemy_kills (id INTEGER PRIMARY KEY AUTOINCREMENT, killed_at TEXT NOT NULL);
             CREATE TABLE item_transactions (id INTEGER PRIMARY KEY AUTOINCREMENT, timestamp TEXT NOT NULL);
             INSERT INTO words_of_power (discovered_at) VALUES
                 ('2026-05-02T03:59:25.322+00:00'),
                 ('2026-04-13 22:01:42');
             INSERT INTO garden_almanac_history (crop_name, captured_at, event_start) VALUES
                 ('Barley', '2026-11-17T12:00:00+00:00', '2026-11-17T22:59:31Z'),
                 ('Carrot', '2026-11-17 16:47:31', NULL);
             INSERT INTO enemy_kills (killed_at) VALUES ('19:29:10'), ('2026-04-13T19:29:10');",
        )
        .unwrap();
        // Pre-migration the earlier T-row misorders: 'T' (0x54) sorts after
        // ' ' (0x20) at position 10, so the noon T-capture reads NEWER than
        // the 16:47 space capture taken almost five hours later.
        let first_before: String = c
            .query_row(
                "SELECT crop_name FROM garden_almanac_history ORDER BY captured_at DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            first_before, "Barley",
            "T-row floats above the later space row"
        );
        migration_v98_timestamp_space_contract(&c).unwrap();
        let wop: String = c
            .query_row(
                "SELECT GROUP_CONCAT(discovered_at, '|') FROM (SELECT discovered_at FROM words_of_power ORDER BY id)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            wop, "2026-05-02 03:59:25|2026-04-13 22:01:42",
            "T-family collapses to contract seconds, space rows byte-identical"
        );
        let garden: Vec<(String, String, Option<String>)> = c
            .prepare(
                "SELECT crop_name, captured_at, event_start FROM garden_almanac_history ORDER BY captured_at DESC",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            garden,
            vec![
                (
                    "Carrot".to_string(),
                    "2026-11-17 16:47:31".to_string(),
                    None
                ),
                (
                    "Barley".to_string(),
                    "2026-11-17 12:00:00".to_string(),
                    Some("2026-11-17 22:59:31".to_string())
                ),
            ],
            "post-migration history orders chronologically; NULL bounds survive"
        );
        // Time-only legacy keeps its bytes (no date to recover); the bare-T
        // kill normalizes.
        let kills: Vec<String> = c
            .prepare("SELECT killed_at FROM enemy_kills ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(kills, vec!["19:29:10", "2026-04-13 19:29:10"]);
        // Absent tables (minimal fixtures) and partial shapes stay no-ops.
        let bare = Connection::open_in_memory().unwrap();
        migration_v98_timestamp_space_contract(&bare).unwrap();
        bare.execute_batch("CREATE TABLE enemy_kills (id INTEGER PRIMARY KEY);")
            .unwrap();
        migration_v98_timestamp_space_contract(&bare).unwrap();
        // Idempotent: a second run rewrites nothing.
        migration_v98_timestamp_space_contract(&c).unwrap();
        let wop_again: String = c
            .query_row(
                "SELECT GROUP_CONCAT(discovered_at, '|') FROM (SELECT discovered_at FROM words_of_power ORDER BY id)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(wop_again, "2026-05-02 03:59:25|2026-04-13 22:01:42");
    }

    #[test]
    fn v99_drops_kill_loot_table_and_adds_join_index() {
        // Pre-v99 shape: link table with both indexes, ledger without the
        // covering index.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE enemy_kills (id INTEGER PRIMARY KEY AUTOINCREMENT, enemy_name TEXT, killed_at TEXT);
             CREATE TABLE enemy_kill_loot (id INTEGER PRIMARY KEY AUTOINCREMENT, kill_id INTEGER NOT NULL, item_name TEXT NOT NULL, quantity INTEGER NOT NULL DEFAULT 1, receipt_ts TEXT);
             CREATE INDEX idx_kill_loot_kill ON enemy_kill_loot(kill_id);
             CREATE INDEX idx_kill_loot_receipt ON enemy_kill_loot(kill_id, item_name, quantity, receipt_ts);
             CREATE TABLE item_transactions (id INTEGER PRIMARY KEY AUTOINCREMENT, character_name TEXT, server_name TEXT, from_entity_id INTEGER, timestamp TEXT);",
        )
        .unwrap();
        migration_v99_drop_kill_loot_link_table(&c).unwrap();
        let gone = |kind: &str, name: &str| -> bool {
            c.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
                [kind, name],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(gone("table", "enemy_kill_loot"), "link table must go");
        assert!(
            gone("index", "idx_kill_loot_kill"),
            "kill-side link index dies with the table"
        );
        assert!(
            gone("index", "idx_kill_loot_receipt"),
            "v94 receipt index dies with the table"
        );
        assert!(!gone("table", "enemy_kills"), "kills table must stay");
        assert!(!gone("table", "item_transactions"), "ledger must stay");
        assert!(
            !gone("index", "idx_item_tx_kill_join"),
            "covering join index must land"
        );
        // Idempotent: a second run is a no-op.
        migration_v99_drop_kill_loot_link_table(&c).unwrap();
        assert!(
            gone("table", "enemy_kill_loot"),
            "second run must stay dropped"
        );
        // Absent tables (minimal fixtures) stay no-ops.
        let bare = Connection::open_in_memory().unwrap();
        migration_v99_drop_kill_loot_link_table(&bare).unwrap();
    }

    #[test]
    fn v100_drops_loot_added_column_keeping_rows() {
        // Pre-v100 shape: v48 ingest-tracking table with the dead column.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE player_prev_ingests (
                content_hash TEXT PRIMARY KEY,
                source_path TEXT,
                ingested_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                kills_added INTEGER NOT NULL DEFAULT 0,
                loot_added INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO player_prev_ingests (content_hash, source_path, kills_added, loot_added)
                VALUES ('abc123', 'Player-prev.log', 7, 0);",
        )
        .unwrap();
        migration_v100_drop_player_prev_loot_added(&c).unwrap();
        let cols: Vec<String> = c
            .prepare("SELECT name FROM pragma_table_info('player_prev_ingests') ORDER BY cid")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            cols,
            vec!["content_hash", "source_path", "ingested_at", "kills_added"],
            "loot_added must go, every surviving column must stay in order"
        );
        let kept: (String, Option<String>, i64) = c
            .query_row(
                "SELECT content_hash, source_path, kills_added FROM player_prev_ingests",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            kept,
            ("abc123".to_string(), Some("Player-prev.log".to_string()), 7),
            "rebuild must preserve rows exactly"
        );
        // Idempotent: a second run is a no-op.
        migration_v100_drop_player_prev_loot_added(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM player_prev_ingests", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "second run must keep the row");
        // Absent table (minimal fixtures) stays a no-op.
        let bare = Connection::open_in_memory().unwrap();
        migration_v100_drop_player_prev_loot_added(&bare).unwrap();
    }

    #[test]
    fn v101_creates_xp_award_ledger_and_backfills_anchor() {
        // Pre-v101 shape: skills table without the anchor column, no ledger.
        // One space-format row, one `T…Z` snapshot row (lexicographic trap:
        // the T-row sorts after same-day space rows).
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE game_state_skills (
                 character_name TEXT NOT NULL,
                 server_name TEXT NOT NULL,
                 skill_id INTEGER NOT NULL,
                 skill_name TEXT NOT NULL,
                 level INTEGER NOT NULL,
                 xp INTEGER NOT NULL DEFAULT 0,
                 last_confirmed_at TEXT NOT NULL,
                 PRIMARY KEY (character_name, server_name, skill_id)
             );
             INSERT INTO game_state_skills
                 (character_name, server_name, skill_id, skill_name, level, xp, last_confirmed_at)
             VALUES ('Alice', 'Dreva', 7, 'Sword', 5, 600, '2026-11-17 12:00:00'),
                    ('Alice', 'Dreva', 8, 'Endurance', 3, 900, '2026-11-17T11:00:00Z');",
        )
        .unwrap();
        migration_v101_xp_award_ledger(&c).unwrap();
        // Ledger lands with the six-column identity key ...
        let key_cols: String = c
            .query_row(
                "SELECT GROUP_CONCAT(name, ',') FROM (SELECT name FROM pragma_table_info('chat_xp_awards') ORDER BY cid)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            key_cols, "character_name,server_name,skill_id,awarded_at,xp,level",
            "ledger identity must be the full award key"
        );
        let pk: String = c
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'chat_xp_awards'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            pk.contains(
                "PRIMARY KEY (character_name, server_name, skill_id, awarded_at, xp, level)"
            ),
            "identity key must be the primary key, got: {pk}"
        );
        // ... and the anchor column lands nullable TEXT with normalized backfill.
        let (coltype, nullable): (String, bool) = c
            .query_row(
                "SELECT type, \"notnull\" = 0 FROM pragma_table_info('game_state_skills')
                   WHERE name = 'xp_snapshot_at'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            coltype, "TEXT",
            "anchor must land TEXT (space-format stamp)"
        );
        assert!(nullable, "anchor must land nullable");
        let anchors: Vec<(String, String)> = c
            .prepare("SELECT skill_name, xp_snapshot_at FROM game_state_skills ORDER BY skill_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            anchors,
            vec![
                ("Sword".to_string(), "2026-11-17 12:00:00".to_string()),
                ("Endurance".to_string(), "2026-11-17 11:00:00".to_string()),
            ],
            "anchor backfills space-normalized (T…Z collapses to the contract)"
        );
        // Identity dedups: a replayed award collapses, a distinct award inserts.
        c.execute(
            "INSERT INTO chat_xp_awards
                 (character_name, server_name, skill_id, awarded_at, xp, level)
             VALUES ('Alice', 'Dreva', 7, '2026-11-17 12:05:00', 50, 5)",
            rusqlite::params![],
        )
        .unwrap();
        c.execute(
            "INSERT OR IGNORE INTO chat_xp_awards
                 (character_name, server_name, skill_id, awarded_at, xp, level)
             VALUES ('Alice', 'Dreva', 7, '2026-11-17 12:05:00', 50, 5)",
            rusqlite::params![],
        )
        .unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM chat_xp_awards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "replayed award identity collapses");
        // Idempotent: a second run keeps rows and anchors.
        migration_v101_xp_award_ledger(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM chat_xp_awards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "second run must keep the ledger row");
        let kept: String = c
            .query_row(
                "SELECT xp_snapshot_at FROM game_state_skills WHERE skill_name = 'Sword'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            kept, "2026-11-17 12:00:00",
            "second run must keep the anchor"
        );
        // Absent skills table (minimal fixtures) still creates the ledger.
        let bare = Connection::open_in_memory().unwrap();
        migration_v101_xp_award_ledger(&bare).unwrap();
        let ledger: bool = bare
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'chat_xp_awards')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(ledger, "ledger must land even without the skills table");
    }

    #[test]
    fn v102_drops_garden_history_keeping_snapshot() {
        // Pre-v102 shape: v41 garden tables with rows in both.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE garden_almanac (
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                crop_name TEXT NOT NULL,
                zone_name TEXT NOT NULL,
                event_start TEXT,
                event_end TEXT,
                is_current INTEGER NOT NULL DEFAULT 0,
                captured_at TEXT NOT NULL
            );
            CREATE TABLE garden_almanac_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                crop_name TEXT NOT NULL,
                zone_name TEXT NOT NULL,
                event_start TEXT,
                event_end TEXT,
                captured_at TEXT NOT NULL
            );
            CREATE INDEX idx_garden_almanac_history_char_server
                ON garden_almanac_history(character_name, server_name);
            CREATE INDEX idx_garden_almanac_history_crop
                ON garden_almanac_history(crop_name, zone_name);
            INSERT INTO garden_almanac
                (character_name, server_name, crop_name, zone_name, is_current, captured_at)
            VALUES ('T', 'Dreva', 'Barley', 'Gazluk', 1, '2026-11-17 16:47:31');
            INSERT INTO garden_almanac_history
                (character_name, server_name, crop_name, zone_name, captured_at)
            VALUES ('T', 'Dreva', 'Barley', 'Gazluk', '2026-11-17 16:47:31');",
        )
        .unwrap();
        migration_v102_drop_garden_almanac_history(&c).unwrap();
        let gone = |kind: &str, name: &str| -> bool {
            c.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
                [kind, name],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(
            gone("table", "garden_almanac_history"),
            "history table must go"
        );
        assert!(
            gone("index", "idx_garden_almanac_history_char_server"),
            "char index dies with the table"
        );
        assert!(
            gone("index", "idx_garden_almanac_history_crop"),
            "crop index dies with the table"
        );
        assert!(!gone("table", "garden_almanac"), "snapshot table must stay");
        let kept: String = c
            .query_row("SELECT crop_name FROM garden_almanac", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, "Barley", "snapshot rows must survive the drop");
        // Idempotent: a second run is a no-op.
        migration_v102_drop_garden_almanac_history(&c).unwrap();
        assert!(
            gone("table", "garden_almanac_history"),
            "second run must stay dropped"
        );
        // Absent table (minimal fixtures) stays a no-op.
        let bare = Connection::open_in_memory().unwrap();
        migration_v102_drop_garden_almanac_history(&bare).unwrap();
    }

    #[test]
    fn v105_adds_nullable_storage_rarity_and_backfills_from_snapshot() {
        // Pre-v105 shape: storage without rarity, two item snapshots for the
        // same key with different rarities, plus cross-character/server rows.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TEXT NOT NULL,
                raw_json TEXT NOT NULL
             );
             CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                item_name TEXT NOT NULL,
                rarity TEXT
             );
             CREATE TABLE game_state_storage (
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                vault_key TEXT NOT NULL,
                instance_id INTEGER NOT NULL,
                item_name TEXT NOT NULL,
                item_type_id INTEGER,
                stack_size INTEGER NOT NULL DEFAULT 1,
                last_confirmed_at TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'log',
                PRIMARY KEY (character_name, server_name, vault_key, instance_id)
             );
             INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice','Dreva','2026-01-01 00:00:00','{}'),
                    ('Alice','Dreva','2026-02-01 00:00:00','{}');
             INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, item_name, rarity)
             VALUES (1,10,'Vault',0,1,'Gift','Rare'),
                    (2,10,'Vault',0,1,'Gift','Epic'),
                    (1,11,'Vault',0,1,'Manual','Uncommon'),
                    (2,11,'Vault',0,1,'Manual','Legendary'),
                    (2,12,'Vault',0,1,'NoRarity',NULL),
                    (2,13,'',0,1,'InventoryOnly','Mythic'),
                    (2,NULL,'Vault',0,1,'NullTypeGift','Epic'),
                    (2,14,'Vault',0,1,'LateGift','Epic');
             INSERT INTO game_state_storage
                (character_name, server_name, vault_key, instance_id, item_name, item_type_id, last_confirmed_at, source)
             VALUES ('Alice','Dreva','Vault',-1,'Gift',10,'2026-01-01','log'),
                    ('Alice','Dreva','Vault',-2,'Manual',11,'2026-01-01','log'),
                    ('Alice','Dreva','Vault',-3,'NoRarity',12,'2026-01-01','log'),
                    ('Alice','Dreva','Vault',-99,'NoMatch',99,'2026-01-01','log'),
                    ('Bob','Dreva','Vault',-1,'Gift',10,'2026-01-01','log'),
                    ('Alice','Other','Vault',-1,'Gift',10,'2026-01-01','log'),
                    ('Alice','Dreva','Vault',-4,'NullTypeGift',NULL,'2026-01-01','log');",
        )
        .unwrap();
        migration_v105_storage_item_rarity(&c).unwrap();

        let (coltype, nullable): (String, bool) = c
            .query_row(
                "SELECT type, \"notnull\" = 0 FROM pragma_table_info('game_state_storage')
                 WHERE name = 'rarity'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(coltype, "TEXT", "rarity lands as TEXT");
        assert!(nullable, "rarity must stay nullable");
        let rows: Vec<(String, String, String, Option<String>)> = c
            .prepare(
                "SELECT character_name, server_name, item_name, rarity
                 FROM game_state_storage
                 ORDER BY character_name, server_name, item_name",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (
                    "Alice".into(),
                    "Dreva".into(),
                    "Gift".into(),
                    Some("Epic".into())
                ),
                (
                    "Alice".into(),
                    "Dreva".into(),
                    "Manual".into(),
                    Some("Legendary".into())
                ),
                ("Alice".into(), "Dreva".into(), "NoMatch".into(), None),
                ("Alice".into(), "Dreva".into(), "NoRarity".into(), None),
                (
                    "Alice".into(),
                    "Dreva".into(),
                    "NullTypeGift".into(),
                    Some("Epic".into())
                ),
                ("Alice".into(), "Other".into(), "Gift".into(), None),
                ("Bob".into(), "Dreva".into(), "Gift".into(), None),
            ],
            "newest snapshot wins deterministically; match char/server/vault/name/type"
        );

        // Fill-only: a value already on the row wins, new NULL rows backfill.
        c.execute(
            "UPDATE game_state_storage SET rarity = 'ManualOverride' WHERE item_name = 'Manual'",
            rusqlite::params![],
        )
        .unwrap();
        c.execute(
            "INSERT INTO game_state_storage
                (character_name, server_name, vault_key, instance_id, item_name, item_type_id, last_confirmed_at, source)
             VALUES ('Alice','Dreva','Vault',-5,'LateGift',14,'2026-01-02','log')",
            rusqlite::params![],
        )
        .unwrap();
        migration_v105_storage_item_rarity(&c).unwrap();
        let manual: Option<String> = c
            .query_row(
                "SELECT rarity FROM game_state_storage WHERE item_name = 'Manual'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            manual.as_deref(),
            Some("ManualOverride"),
            "existing values survive"
        );
        let fresh: Option<String> = c
            .query_row(
                "SELECT rarity FROM game_state_storage
                 WHERE character_name = 'Alice' AND instance_id = -5",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            fresh.as_deref(),
            Some("Epic"),
            "new NULL rows still backfill"
        );

        // Absent tables (minimal fixtures) stay no-ops.
        let bare = Connection::open_in_memory().unwrap();
        migration_v105_storage_item_rarity(&bare).unwrap();
    }

    #[test]
    fn v105_adds_snapshot_rarity_column_on_legacy_db_and_backfills() {
        // Legacy shape: snapshot items predate rarity, and storage has no
        // rarity either. The backfill must add the snapshot column before it
        // reads csi.rarity.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TEXT NOT NULL,
                raw_json TEXT NOT NULL
             );
             CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                item_name TEXT NOT NULL
             );
             CREATE TABLE game_state_storage (
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                vault_key TEXT NOT NULL,
                instance_id INTEGER NOT NULL,
                item_name TEXT NOT NULL,
                item_type_id INTEGER,
                stack_size INTEGER NOT NULL DEFAULT 1,
                last_confirmed_at TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'log',
                PRIMARY KEY (character_name, server_name, vault_key, instance_id)
             );
             INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('T','Dreva','2026-01-01 00:00:00','{}');
             INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, item_name)
             VALUES (1,10,'Vault',0,1,'Gift');
             INSERT INTO game_state_storage
                (character_name, server_name, vault_key, instance_id, item_name, item_type_id, last_confirmed_at, source)
             VALUES ('T','Dreva','Vault',-1,'Gift',10,'2026-01-01','log');",
        )
        .unwrap();
        migration_v105_storage_item_rarity(&c).unwrap();

        let coltype: String = c
            .query_row(
                "SELECT type FROM pragma_table_info('character_snapshot_items')
                 WHERE name = 'rarity'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            coltype, "TEXT",
            "legacy snapshot tables gain nullable rarity"
        );

        // The newly added column is readable by the backfill.
        c.execute(
            "UPDATE character_snapshot_items SET rarity = 'Epic' WHERE item_name = 'Gift'",
            rusqlite::params![],
        )
        .unwrap();
        migration_v105_storage_item_rarity(&c).unwrap();
        let rarity: Option<String> = c
            .query_row(
                "SELECT rarity FROM game_state_storage WHERE item_name = 'Gift'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            rarity.as_deref(),
            Some("Epic"),
            "backfill reads the added column"
        );

        // Snapshots without any storage table still gain the column.
        let bare = Connection::open_in_memory().unwrap();
        bare.execute_batch(
            "CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TEXT NOT NULL,
                raw_json TEXT NOT NULL
             );
             CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                item_name TEXT NOT NULL
             );",
        )
        .unwrap();
        migration_v105_storage_item_rarity(&bare).unwrap();
        let cols: i64 = bare
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('character_snapshot_items')
                 WHERE name = 'rarity'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cols, 1, "snapshot column lands even with no storage table");
    }

    #[test]
    fn v105_backfill_pairs_twin_storage_instances_by_synthetic_id() {
        // Two same-key stacks in one vault carry different rarities; the
        // writer numbers them -1/-2 over the filtered snapshot rows, so the
        // backfill must pair by synthetic instance id, not just identity.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_item_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                snapshot_timestamp TEXT NOT NULL,
                raw_json TEXT NOT NULL
             );
             CREATE TABLE character_snapshot_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_snapshot_id INTEGER NOT NULL,
                type_id INTEGER NOT NULL,
                storage_vault TEXT NOT NULL DEFAULT '',
                is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                stack_size INTEGER NOT NULL,
                item_name TEXT NOT NULL,
                rarity TEXT
             );
             CREATE TABLE game_state_storage (
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                vault_key TEXT NOT NULL,
                instance_id INTEGER NOT NULL,
                item_name TEXT NOT NULL,
                item_type_id INTEGER,
                stack_size INTEGER NOT NULL DEFAULT 1,
                last_confirmed_at TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'log',
                PRIMARY KEY (character_name, server_name, vault_key, instance_id)
             );
             INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('T','Dreva','2026-01-01 00:00:00','{}');
             INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, item_name, rarity)
             VALUES (1,10,'Vault',0,1,'Twin','Common'),
                    (1,10,'Vault',0,1,'Twin','Epic');
             INSERT INTO game_state_storage
                (character_name, server_name, vault_key, instance_id, item_name, item_type_id, last_confirmed_at, source)
             VALUES ('T','Dreva','Vault',-1,'Twin',10,'2026-01-01','snapshot'),
                    ('T','Dreva','Vault',-2,'Twin',10,'2026-01-01','snapshot');",
        )
        .unwrap();
        migration_v105_storage_item_rarity(&c).unwrap();

        let rows: Vec<(i64, Option<String>)> = c
            .prepare("SELECT instance_id, rarity FROM game_state_storage ORDER BY instance_id DESC")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (-1, Some("Common".to_string())),
                (-2, Some("Epic".to_string())),
            ],
            "each twin instance keeps its own snapshot rarity"
        );
    }

    #[test]
    fn v105_replays_rarity_from_stored_raw_json() {
        // Old importers never parsed Rarity, so every snapshot row starts
        // NULL even though the stored report still carries it.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            r#"CREATE TABLE character_item_snapshots (
                   id INTEGER PRIMARY KEY AUTOINCREMENT,
                   character_name TEXT NOT NULL,
                   server_name TEXT NOT NULL,
                   snapshot_timestamp TEXT NOT NULL,
                   raw_json TEXT NOT NULL
               );
               CREATE TABLE character_snapshot_items (
                   id INTEGER PRIMARY KEY AUTOINCREMENT,
                   item_snapshot_id INTEGER NOT NULL,
                   type_id INTEGER NOT NULL,
                   storage_vault TEXT NOT NULL DEFAULT '',
                   is_in_inventory BOOLEAN NOT NULL DEFAULT 0,
                   stack_size INTEGER NOT NULL,
                   item_name TEXT NOT NULL,
                   rarity TEXT
               );
               CREATE TABLE game_state_storage (
                   character_name TEXT NOT NULL,
                   server_name TEXT NOT NULL,
                   vault_key TEXT NOT NULL,
                   instance_id INTEGER NOT NULL,
                   item_name TEXT NOT NULL,
                   item_type_id INTEGER,
                   stack_size INTEGER NOT NULL DEFAULT 1,
                   last_confirmed_at TEXT NOT NULL,
                   source TEXT NOT NULL DEFAULT 'log',
                   PRIMARY KEY (character_name, server_name, vault_key, instance_id)
               );
               INSERT INTO character_item_snapshots
                   (character_name, server_name, snapshot_timestamp, raw_json)
               VALUES ('T','Dreva','2026-01-01 00:00:00','{"Items":[
                   {"TypeID":10,"StorageVault":"V","StackSize":1,"Value":1,"Name":"Gift","Rarity":"Epic"},
                   {"TypeID":11,"StorageVault":"V","StackSize":1,"Value":1,"Name":"Kept","Rarity":"Legendary"},
                   {"TypeID":10,"StorageVault":"V","StackSize":1,"Value":1,"Name":"NoRarity"}
               ]}');
               INSERT INTO character_snapshot_items
                   (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, item_name, rarity)
               VALUES (1,10,'V',0,1,'Gift',NULL),
                      (1,11,'V',0,1,'Kept','Uncommon'),
                      (1,10,'V',0,1,'NoRarity',NULL);
               INSERT INTO game_state_storage
                   (character_name, server_name, vault_key, instance_id, item_name, item_type_id, last_confirmed_at, source)
               VALUES ('T','Dreva','V',-1,'Gift',10,'2026-01-01','snapshot'),
                      ('T','Dreva','V',-2,'Kept',11,'2026-01-01','snapshot'),
                      ('T','Dreva','V',-3,'NoRarity',10,'2026-01-01','log');"#,
        )
        .unwrap();
        migration_v105_storage_item_rarity(&c).unwrap();

        let snapshot: Vec<(String, Option<String>)> = c
            .prepare("SELECT item_name, rarity FROM character_snapshot_items ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            snapshot,
            vec![
                ("Gift".to_string(), Some("Epic".to_string())),
                ("Kept".to_string(), Some("Uncommon".to_string())),
                ("NoRarity".to_string(), None),
            ],
            "raw_json replay fills NULL snapshot rarity but keeps known values"
        );

        let storage: Vec<(i64, Option<String>)> = c
            .prepare("SELECT instance_id, rarity FROM game_state_storage ORDER BY instance_id DESC")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            storage,
            vec![
                (-1, Some("Epic".to_string())),
                (-2, Some("Uncommon".to_string())),
                (-3, None),
            ],
            "storage backfill sees the replayed snapshot rarity"
        );
    }
    #[test]
    fn migration_v106_replays_npc_favor_details_fill_only() {
        type FavorRow = (
            i64,
            String,
            Option<f64>,
            Option<i64>,
            Option<String>,
            Option<String>,
            Option<i64>,
        );

        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE character_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                raw_json TEXT NOT NULL
            );
            INSERT INTO character_snapshots (raw_json) VALUES
                ('{\"NPCs\":{\"Elune\":{\"Favor\":42.5,\"CouncilsSpent\":3,\"VendorResetTime\":\"2026-10-21T12:00:00\",\"PlayerNotes\":\"eluned\"},\"Raina\":{\"Favor\":7,\"CouncilsSpentAtVendor\":2,\"PlayerNotes\":\"raina\"},\"Bendith\":{}}}'),
                ('not-json'),
                ('{\"Other\":{}}');
            CREATE TABLE character_npc_favor (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                snapshot_id INTEGER NOT NULL,
                npc_key TEXT NOT NULL,
                favor REAL,
                councils_spent_at_vendor INTEGER,
                vendor_reset_time TEXT,
                player_notes TEXT,
                gifts_this_week INTEGER
            );
            INSERT INTO character_npc_favor
                (snapshot_id, npc_key, favor, gifts_this_week)
            VALUES (1, 'Elune', 42, 4), (1, 'Raina', NULL, NULL),
                   (1, 'Bendith', NULL, NULL), (2, 'Elune', NULL, NULL),
                   (3, 'Elune', NULL, NULL);",
        )
        .unwrap();
        migration_v106_npc_favor_details_replay(&c).unwrap();
        let rows: Vec<FavorRow> = c
            .prepare(
                "SELECT snapshot_id, npc_key, favor, councils_spent_at_vendor,
                        vendor_reset_time, player_notes, gifts_this_week
                 FROM character_npc_favor ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (
                    1,
                    "Elune".into(),
                    Some(42.0),
                    Some(3),
                    Some("2026-10-21T12:00:00".into()),
                    Some("eluned".into()),
                    Some(4),
                ),
                (
                    1,
                    "Raina".into(),
                    Some(7.0),
                    Some(2),
                    None,
                    Some("raina".into()),
                    None,
                ),
                (1, "Bendith".into(), None, None, None, None, None),
                (2, "Elune".into(), None, None, None, None, None),
                (3, "Elune".into(), None, None, None, None, None),
            ],
            "fill-only replay: JSON keys fill NULL cells; existing values, absent keys, malformed JSON and missing NPCs survive"
        );
    }

    #[test]
    fn v107_identity_table_exists_for_already_migrated_db() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE backfill_cursors (
                backfill TEXT NOT NULL,
                file_path TEXT NOT NULL,
                last_position INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (backfill, file_path)
             );
             CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO schema_migrations (version) VALUES (107);",
        )
        .unwrap();
        run_migrations(&c, None).unwrap();
        let tables: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='backfill_file_identity'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1);
        run_migrations(&c, None).unwrap();
    }

    #[test]
    fn migration_v111_drops_legacy_remembered_gear_and_rejects_empty_fingerprints() {
        let c = Connection::open_in_memory().unwrap();
        // Recreate a v110 database: remembered gear exists with the v110 empty
        // default and holds both pre-fingerprint and old-Epic rows.
        c.execute_batch(
            "CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO schema_migrations (version) VALUES (110);
             CREATE TABLE build_remembered_gear (
                character_id TEXT NOT NULL,
                equip_slot TEXT NOT NULL,
                item_id INTEGER NOT NULL,
                updated_at TEXT NOT NULL DEFAULT (datetime('now')),
                fingerprint TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (character_id, equip_slot)
             );
             INSERT INTO build_remembered_gear (character_id, equip_slot, item_id)
              VALUES ('A@Dreva', 'Head', 42);
             INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
              VALUES ('A@Dreva', 'Chest', 43, '43|Item|Epic|OldPower:1:0');",
        )
        .unwrap();
        run_migrations(&c, None).unwrap();

        let remaining: i64 = c
            .query_row("SELECT COUNT(*) FROM build_remembered_gear", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(remaining, 0, "v111 clears all pre-existing cache rows");

        // The rebuilt schema has no default and rejects empty fingerprints.
        let missing_fp = c
            .execute(
                "INSERT INTO build_remembered_gear (character_id, equip_slot, item_id)
                 VALUES ('A@Dreva', 'Head', 42)",
                [],
            )
            .unwrap_err();
        assert!(
            missing_fp.to_string().contains("NOT NULL"),
            "fingerprint has no default: {missing_fp}"
        );
        let empty_fp = c
            .execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES ('A@Dreva', 'Head', 42, '')",
                [],
            )
            .unwrap_err();
        assert!(
            empty_fp.to_string().contains("CHECK"),
            "empty fingerprint rejected by CHECK: {empty_fp}"
        );
        c.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES ('A@Dreva', 'Head', 42, '42|Item|Legendary|')",
            rusqlite::params![],
        )
        .unwrap();
    }

    #[test]
    fn migration_v114_preserves_user_timers_and_adds_partial_client_id_index() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             INSERT INTO schema_migrations (version) VALUES (113);
             CREATE TABLE user_timers (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                character_name TEXT NOT NULL,
                server_name TEXT NOT NULL,
                label TEXT NOT NULL,
                duration_seconds INTEGER NOT NULL,
                started_at TEXT NOT NULL,
                paused_at TEXT,
                area_key TEXT,
                source TEXT NOT NULL DEFAULT 'manual'
             );
             CREATE INDEX idx_user_timers_char_server
                ON user_timers(character_name, server_name);
             INSERT INTO user_timers
                (character_name, server_name, label, duration_seconds,
                 started_at, paused_at, area_key, source)
             VALUES
                ('Alice', 'Dreva', 'Old running', 60, '2026-12-30 10:00:00',
                 NULL, NULL, 'manual'),
                ('Alice', 'Dreva', 'Old paused', 120, '2026-12-30 10:05:00',
                 '2026-12-30 10:06:00', 'zone', 'manual');",
        )
        .unwrap();
        run_migrations(&c, None).unwrap();
        assert_eq!(crate::db::get_schema_version(&c).unwrap(), 116);

        let rows: Vec<(i64, String, Option<String>)> = {
            let mut stmt = c
                .prepare("SELECT id, label, client_id FROM user_timers ORDER BY id")
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(rows.len(), 2, "existing rows preserved");
        assert_eq!(rows[0], (1, "Old running".to_string(), None));
        assert_eq!(rows[1], (2, "Old paused".to_string(), None));

        let index_sql: String = c
            .query_row(
                "SELECT sql FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_user_timers_client_id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let upper = index_sql.to_uppercase();
        assert!(upper.contains("UNIQUE"), "{index_sql}");
        assert!(upper.contains("WHERE CLIENT_ID IS NOT NULL"), "{index_sql}");

        // NULL client_id rows may repeat (partial index); non-NULL duplicates
        // within one character/server are rejected; other identities may reuse.
        c.execute(
            "INSERT INTO user_timers
                (character_name, server_name, label, duration_seconds,
                 started_at, source)
             VALUES ('Alice', 'Dreva', 'Legacy null', 30,
                     '2026-12-30 10:10:00', 'manual')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO user_timers
                (character_name, server_name, label, duration_seconds,
                 started_at, source, client_id)
             VALUES ('Alice', 'Dreva', 'New A', 30,
                     '2026-12-30 10:11:00', 'manual', 'cid-1')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO user_timers
                (character_name, server_name, label, duration_seconds,
                 started_at, source, client_id)
             VALUES ('Alice', 'Dreva', 'New B', 30,
                     '2026-12-30 10:12:00', 'manual', 'cid-1')",
            [],
        )
        .unwrap_err();
        c.execute(
            "INSERT INTO user_timers
                (character_name, server_name, label, duration_seconds,
                 started_at, source, client_id)
             VALUES ('Bob', 'Dreva', 'New C', 30,
                     '2026-12-30 10:13:00', 'manual', 'cid-1')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn fresh_db_runs_all_migrations_to_head() {
        let c = Connection::open_in_memory().unwrap();
        run_migrations(&c, None).unwrap();
        assert_eq!(crate::db::get_schema_version(&c).unwrap(), 116);
        let empty_fp = c
            .execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES ('A@Dreva', 'Head', 42, '')",
                [],
            )
            .unwrap_err();
        assert!(empty_fp.to_string().contains("CHECK"));
        c.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES ('A@Dreva', 'Head', 42, '42|Item|Legendary|')",
            rusqlite::params![],
        )
        .unwrap();
    }

    #[test]
    fn migration_v111_upgrade_clears_remembered_gear_and_canonicalizes_presets() {
        let c = Connection::open_in_memory().unwrap();
        {
            // Recreate a v110 database: presets and remembered gear carry
            // legacy Name@Unknown keys, and remembered gear has the v110 shape.
            c.execute_batch(
                "CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY,
                    applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
                 );
                 INSERT INTO schema_migrations (version) VALUES (110);
                 CREATE TABLE user_characters (
                    character_name TEXT NOT NULL,
                    server_name TEXT NOT NULL,
                    source TEXT NOT NULL
                 );
                 CREATE TABLE character_item_snapshots (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    character_name TEXT NOT NULL,
                    server_name TEXT NOT NULL,
                    snapshot_timestamp TIMESTAMP NOT NULL,
                    raw_json TEXT NOT NULL
                 );
                 CREATE TABLE build_presets (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    character_id TEXT NOT NULL,
                    name TEXT NOT NULL
                 );
                 CREATE TABLE build_remembered_gear (
                    character_id TEXT NOT NULL,
                    equip_slot TEXT NOT NULL,
                    item_id INTEGER NOT NULL,
                    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
                    fingerprint TEXT NOT NULL DEFAULT '',
                    PRIMARY KEY (character_id, equip_slot)
                 );
                 INSERT INTO user_characters VALUES ('Alice','Dreva','manual');
                 INSERT INTO build_presets (character_id,name) VALUES
                    ('Alice@Unknown','AliasBuild'), ('Alice@Dreva','RealBuild');
                 INSERT INTO build_remembered_gear (character_id,equip_slot,item_id)
                    VALUES ('Alice@Unknown','Head',1);",
            )
            .unwrap();
        }
        run_migrations(&c, None).unwrap();
        assert_eq!(crate::db::get_schema_version(&c).unwrap(), 116);
        let presets: Vec<(String, String)> = c
            .prepare("SELECT character_id, name FROM build_presets ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            presets,
            vec![
                ("Alice@Dreva".into(), "AliasBuild".into()),
                ("Alice@Dreva".into(), "RealBuild".into()),
            ],
            "legacy alias presets move to the canonical resolved server"
        );
        let remaining: i64 = c
            .query_row("SELECT COUNT(*) FROM build_remembered_gear", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(remaining, 0, "v111 clears all pre-existing cache rows");
    }

    #[test]
    fn migration_v111_normalizer_handles_missing_identity_source_tables() {
        let no_sources = Connection::open_in_memory().unwrap();
        no_sources
            .execute_batch(
                "CREATE TABLE build_presets (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    character_id TEXT NOT NULL,
                    name TEXT NOT NULL
                 );
                 INSERT INTO build_presets (character_id, name) VALUES ('Alice@Unknown', 'Legacy');",
            )
            .unwrap();
        normalize_planner_character_identity(&no_sources).unwrap();
        let row: (String, String) = no_sources
            .query_row("SELECT character_id, name FROM build_presets", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(row, ("Alice@Unknown".into(), "Legacy".into()));

        let users_only = Connection::open_in_memory().unwrap();
        users_only
            .execute_batch(
                "CREATE TABLE user_characters (
                    character_name TEXT NOT NULL,
                    server_name TEXT NOT NULL,
                    source TEXT NOT NULL
                 );
                 INSERT INTO user_characters VALUES ('Alice', 'Dreva', 'manual');
                 CREATE TABLE build_presets (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    character_id TEXT NOT NULL,
                    name TEXT NOT NULL
                 );
                 INSERT INTO build_presets (character_id, name) VALUES ('Alice@Unknown', 'Legacy');",
            )
            .unwrap();
        normalize_planner_character_identity(&users_only).unwrap();
        let character_id: String = users_only
            .query_row("SELECT character_id FROM build_presets", [], |r| r.get(0))
            .unwrap();
        assert_eq!(character_id, "Alice@Dreva");
    }

    #[test]
    fn migration_v111_normalizer_merges_remembered_conflicts_and_keeps_fallback() {
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES
                ('Alice','Dreva','manual'),
                ('Carol','Dreva','manual'),
                ('Carol','Zoltan','manual'),
                ('Dave','Unknown','manual'),
                ('Eve','Dreva','manual');
             INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES
                ('Bob','Dreva','2026-01-01','{}'),
                ('Bob','Zoltan','2026-02-01','{}'),
                ('Eve','Unknown','2026-03-01','{}');
             INSERT INTO build_presets (character_id,name) VALUES
                ('Alice@Unknown','AliasBuild'),
                ('Alice@Dreva','RealBuild'),
                ('AliceNoServer@Unknown','NoRealServer'),
                ('Bob@Unknown','LatestSnapshot'),
                ('Carol@Unknown','AmbiguousServers'),
                ('Dave@Unknown','LiteralUnknown'),
                ('Eve@Unknown','NonRealSnapshot');
             INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint, augment_power, updated_at)
             VALUES
                ('Alice@Unknown','Head',1,'1|H|Epic|','AliasPower','2026-01-01'),
                ('Alice@Unknown','Chest',2,'2|C|Epic|',NULL,'2026-01-02'),
                ('Alice@Dreva','Head',9,'9|H|Epic|','RealPower','2026-01-03');",
        )
        .unwrap();
        normalize_planner_character_identity(&c).unwrap();
        let presets: Vec<(String, String)> = c
            .prepare("SELECT character_id, name FROM build_presets ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            presets,
            vec![
                ("Alice@Dreva".into(), "AliasBuild".into()),
                ("Carol@Unknown".into(), "AmbiguousServers".into()),
                ("Bob@Zoltan".into(), "LatestSnapshot".into()),
                ("Dave@Unknown".into(), "LiteralUnknown".into()),
                ("AliceNoServer@Unknown".into(), "NoRealServer".into()),
                ("Eve@Dreva".into(), "NonRealSnapshot".into()),
                ("Alice@Dreva".into(), "RealBuild".into()),
            ]
        );
        let remembered: Vec<(String, String, i64, Option<String>, String)> = c
            .prepare(
                "SELECT character_id, equip_slot, item_id, augment_power, updated_at
                 FROM build_remembered_gear ORDER BY equip_slot",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            remembered,
            vec![
                (
                    "Alice@Dreva".into(),
                    "Chest".into(),
                    2,
                    None,
                    "2026-01-02".into()
                ),
                (
                    "Alice@Dreva".into(),
                    "Head".into(),
                    9,
                    Some("RealPower".into()),
                    "2026-01-03".into()
                ),
            ],
            "alias-only slots move with metadata; real-server conflict wins"
        );
    }

    #[test]
    fn migration_v111_normalizer_canonicalizes_every_raw_planner_key() {
        let c = crate::db::test_db::connection();
        c.execute_batch(
            "INSERT INTO user_characters (character_name,server_name,source)
             VALUES ('Alice',' Dreva ','manual');
             INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice',' Dreva ',1,'{}');
             INSERT INTO build_presets (character_id,name) VALUES
                ('Alice@ Dreva ','PaddedPreset'),
                ('Alice@Unknown','FallbackPreset'),
                ('Alice@Dreva','CanonicalPreset'),
                ('Bob@ Dreva ','PaddedOnly');
             INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint, updated_at)
             VALUES
                ('Alice@ Dreva ','Head',1,'1|H|Epic|','2026-01-01'),
                ('Alice@ Dreva ','Chest',2,'2|C|Epic|','2026-01-02'),
                ('Alice@Dreva','Head',9,'9|H|Epic|','2026-01-03');",
        )
        .unwrap();

        normalize_planner_character_identity(&c).unwrap();
        let presets: Vec<(String, String)> = c
            .prepare("SELECT character_id, name FROM build_presets ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            presets,
            vec![
                ("Alice@Dreva".into(), "CanonicalPreset".into()),
                ("Alice@Dreva".into(), "FallbackPreset".into()),
                ("Bob@Dreva".into(), "PaddedOnly".into()),
                ("Alice@Dreva".into(), "PaddedPreset".into()),
            ]
        );
        let remembered: Vec<(String, String, i64, String)> = c
            .prepare(
                "SELECT character_id, equip_slot, item_id, updated_at
                 FROM build_remembered_gear ORDER BY equip_slot",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            remembered,
            vec![
                ("Alice@Dreva".into(), "Chest".into(), 2, "2026-01-02".into()),
                ("Alice@Dreva".into(), "Head".into(), 9, "2026-01-03".into()),
            ]
        );
        // Second run is idempotent.
        normalize_planner_character_identity(&c).unwrap();
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM build_remembered_gear", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 2);
    }
}
#[cfg(test)]
mod v112_twin_repair_tests {
    use super::*;
    use rusqlite::Connection;

    const TS: &str = "26-11-17 08:50:27";

    fn migrated() -> Connection {
        crate::db::test_db::connection()
    }

    fn insert(
        c: &Connection,
        line: Option<&str>,
        details: Option<&str>,
        entity: Option<i64>,
    ) -> i64 {
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', ?2, ?3, ?4)",
            rusqlite::params![TS, entity, line, details],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    /// Insert a chat-status loot row whose `source_line_id` is stored as a
    /// BLOB (the shape a bad cast or an import can leave behind).
    fn insert_blob_line(c: &Connection, line: &[u8], details: Option<&str>) -> i64 {
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', NULL, ?2, ?3)",
            rusqlite::params![TS, line, details],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    fn column(c: &Connection, table: &str) -> Vec<String> {
        let sql = format!("SELECT COALESCE(source_line_id, 'NULL') FROM {table} ORDER BY id");
        let mut stmt = c.prepare(&sql).unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn table_exists(c: &Connection, table: &str) -> bool {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn deletes_orphaned_english_and_keeps_claimed_rows() {
        let c = migrated();
        insert(&c, Some("Chat.log:100"), None, None); // orphan English
        insert(&c, Some("Chat.log:160"), Some("{\"json_twin\":true}"), None);
        insert(&c, Some("Chat.log:300"), None, Some(42)); // entity-claimed English
        insert(&c, Some("Chat.log:360"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(
            column(&c, "item_transactions"),
            vec!["Chat.log:160", "Chat.log:300", "Chat.log:360"]
        );
        assert!(!table_exists(&c, "item_transactions_quarantine"));
        // Direct re-run: this fixture leaves no unclaimed English candidate,
        // so nothing further is deleted. Not a general guarantee: a pending
        // JSON peer can pair another row on a re-run (one-shot, version-gated).
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(
            column(&c, "item_transactions"),
            vec!["Chat.log:160", "Chat.log:300", "Chat.log:360"]
        );
    }

    #[test]
    fn canonicalizes_completed_json_first_pair() {
        let c = migrated();
        insert(
            &c,
            Some("Chat.log:160"),
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}"),
            None,
        );
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["Chat.log:100"]);
        let (claimed, json, english): (Option<String>, Option<i64>, Option<String>) = c
            .query_row(
                "SELECT twin_claimed_by, twin_json, twin_english_claimed_by
                   FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(claimed.as_deref(), Some("Chat.log:160"));
        assert_eq!(json, None);
        assert_eq!(english, None);
    }

    #[test]
    fn never_pairs_across_files_or_null_line_ids() {
        let c = migrated();
        insert(&c, Some("a.log:100"), None, None);
        insert(&c, Some("b.log:120"), Some("{\"json_twin\":true}"), None);
        insert(&c, None, None, None);
        insert(&c, Some("b.log:200"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions").len(), 4);
    }

    #[test]
    fn repairs_multiple_pairs_per_key_deterministically() {
        let c = migrated();
        insert(&c, Some("f:100"), None, None);
        insert(&c, Some("f:200"), None, None);
        insert(&c, Some("f:150"), Some("{\"json_twin\":true}"), None);
        insert(&c, Some("f:250"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["f:150", "f:250"]);
    }

    #[test]
    fn tagged_english_row_is_never_deleted() {
        let c = migrated();
        insert(&c, Some("f:100"), Some("{\"survey_use_id\":7}"), None);
        insert(&c, Some("f:160"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions").len(), 2);
    }

    /// Corrupted-structure JSONB (TODO 245): a flipped byte inside the
    /// `survey_use_id` member name keeps `json_valid(...,10)=1` and
    /// `json_type='object'` while the member becomes unextractable, so
    /// the SQL eligibility filter alone would treat the tagged row as
    /// untagged and the orphan pass would DELETE it. The pass
    /// deep-validates details (serde over the JSON text form) and keeps
    /// unparseable rows. Pre-fix this row is deleted.
    #[test]
    fn orphan_pass_keeps_corrupted_structure_tagged_row() {
        let c = migrated();
        let blob: Vec<u8> = c
            .query_row("SELECT jsonb('{\"survey_use_id\":7}')", [], |r| r.get(0))
            .unwrap();
        let mut bad = blob.clone();
        bad[5] = 0xFF; // inside the "survey_use_id" member name bytes
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', NULL, 'f:100', ?2)",
            rusqlite::params![TS, bad],
        )
        .unwrap();
        insert(&c, Some("f:200"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(
            column(&c, "item_transactions"),
            vec!["f:100", "f:200"],
            "corrupted-structure tagged row survives (deep-validate gate)"
        );
    }

    /// Mutant-killing pin for the `json_valid(source_details, 10)` flag in
    /// the English orphan filter: a superficial JSONB blob is flag-6 valid
    /// but flag-10 invalid. Correct code takes the `ELSE 0` branch
    /// (ineligible, row survives); a flag-6 revert would read the
    /// flag-10-guarded generated `survey_use_id` as NULL and pair + delete
    /// the row.
    /// Mutant: `json_valid(source_details, 10)` -> `json_valid(source_details, 6)`
    /// in the English orphan filter -> only the `f:200` row remains.
    #[test]
    fn superficial_jsonb_english_orphan_is_not_paired() {
        let c = migrated();
        // JSONB object declaring 12 payload bytes: the valid `json_twin: true`
        // pair (11 bytes) plus a 0x03 int with no payload (same shape as
        // generated_twin_markers_reject_superficial_jsonb).
        let mut blob = vec![0xCC, 0x0C, 0x79];
        blob.extend_from_slice(b"json_twin");
        blob.extend_from_slice(&[0x01, 0x03]);
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', NULL, 'f:100', ?2)",
            rusqlite::params![TS, blob],
        )
        .unwrap();
        insert(&c, Some("f:200"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["f:100", "f:200"]);
    }

    /// Mutant-killing pin for the canonicalization NULL guard: a completed
    /// pair whose JSON line id is unparseable-at-write (NULL) keeps its peer
    /// reference and markers instead of being rewritten to a marker-less row.
    #[test]
    fn canonicalization_skips_completed_pair_with_null_json_line_id() {
        let c = migrated();
        insert(
            &c,
            None,
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}"),
            None,
        );
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["NULL"]);
        let (json, english): (Option<i64>, Option<String>) = c
            .query_row(
                "SELECT twin_json, twin_english_claimed_by FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(json, Some(1));
        assert_eq!(english.as_deref(), Some("Chat.log:100"));
    }

    #[test]
    fn canonicalization_preserves_survey_use_id() {
        let c = migrated();
        insert(
            &c,
            Some("Chat.log:160"),
            Some(
                "{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\",\"survey_use_id\":7}",
            ),
            None,
        );
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["Chat.log:100"]);
        let survey_use_id: Option<i64> = c
            .query_row("SELECT survey_use_id FROM item_transactions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(survey_use_id, Some(7));
    }
    /// Mutant-killing pin for the generated-column `json_valid` guard: a row
    /// with malformed `source_details` reads as NULL markers (never an SQL
    /// error) through the whole migration.
    #[test]
    fn generated_twin_markers_tolerate_malformed_source_details() {
        let c = migrated();
        insert(&c, Some("f:100"), Some("not-json"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["f:100"]);
        let (json, claimed, english): (Option<i64>, Option<String>, Option<String>) = c
            .query_row(
                "SELECT twin_json, twin_claimed_by, twin_english_claimed_by
                   FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((json, claimed, english), (None, None, None));
    }

    #[test]
    fn intervening_offset_blocks_pairing_in_migration() {
        let c = migrated();
        insert(&c, Some("f:100"), None, None); // orphan English
        insert(&c, Some("f:150"), None, Some(42)); // same-key row between
        insert(&c, Some("f:200"), Some("{\"json_twin\":true}"), None); // pending JSON
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(
            column(&c, "item_transactions"),
            vec!["f:100", "f:150", "f:200"]
        );
    }

    /// Mutant-killing pin for `typeof(source_line_id) = 'text'` in the
    /// canonicalization UPDATE: a completed pair whose line id is a BLOB would
    /// feed that BLOB to `json_set`, which aborts the migration with "JSON
    /// cannot hold BLOB values". With the guard the migration completes and
    /// the row keeps its line id, details and markers untouched.
    #[test]
    fn canonicalization_skips_blob_line_id() {
        let c = migrated();
        let blob = [0xFFu8];
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', NULL, ?2, ?3)",
            rusqlite::params![
                TS,
                &blob[..],
                "{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}"
            ],
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let (kind, line, details, json, english): (
            String,
            String,
            Option<String>,
            Option<i64>,
            Option<String>,
        ) = c
            .query_row(
                "SELECT typeof(source_line_id), hex(source_line_id), source_details,
                        twin_json, twin_english_claimed_by
                   FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(kind, "blob");
        assert_eq!(line, "FF");
        assert_eq!(
            details.as_deref(),
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}")
        );
        assert_eq!(json, Some(1));
        assert_eq!(english.as_deref(), Some("Chat.log:100"));
    }

    /// Heal + orphan-pass interaction for blob-stored ids (TODO 252). The
    /// completed JSON-first twin's `source_line_id` is a valid-UTF-8 BLOB,
    /// so the completed-pair canonicalization UPDATE (which requires
    /// `typeof(source_line_id) = 'text'` before handing the id to
    /// `json_set`) skips it — but the legacy-twin heal that runs next
    /// decodes parseable BLOB ids and rewrites them as canonical text, so
    /// the row's id becomes text while its `json_twin`/`english_claimed_by`
    /// markers and details stay untouched. The healed offset 500 still
    /// joins the same-key offset set in the orphan pass and keeps the
    /// English receipt it names from being cross-paired with (and
    /// deleted by) the later pending twin at 600.
    /// Preservation lock for the orphan pairing after the heal; the
    /// heal's BLOB->text conversion is mutant-killed by
    /// `v112_heals_blob_stored_padded_twin_line_id_to_text` (its
    /// `typeof` assert fails if the blob heal is removed).
    #[test]
    fn orphan_pass_decodes_blob_offset_that_canonicalization_skips() {
        let c = migrated();
        insert(&c, Some("Chat.log:100"), None, None); // English receipt
        insert_blob_line(
            &c,
            b"Chat.log:500",
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}"),
        );
        insert(&c, Some("Chat.log:600"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        // The blob heal rewrote the id to canonical text (TODO 252);
        // the orphan pass still saw offset 500 and spared the English row ...
        let (kind, line, details, json, english): (
            String,
            String,
            Option<String>,
            Option<i64>,
            Option<String>,
        ) = c
            .query_row(
                "SELECT typeof(source_line_id), hex(source_line_id), source_details,
                        twin_json, twin_english_claimed_by
                   FROM item_transactions WHERE source_details LIKE '%english_claimed_by%'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            kind, "text",
            "blob heal rewrote the parseable BLOB id as text"
        );
        assert_eq!(line, "436861742E6C6F673A353030");
        assert_eq!(
            details.as_deref(),
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}")
        );
        assert_eq!(json, Some(1));
        assert_eq!(english.as_deref(), Some("Chat.log:100"));
        // ... and the orphan pass still saw 500 (now as healed text): the English row survives.
        let english: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM item_transactions WHERE source_line_id = 'Chat.log:100'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(english, 1);
        let total: i64 = c
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 3);
    }

    /// Pending-JSON blob twin after the TODO 252 heal: a pending twin
    /// whose `source_line_id` is a valid-UTF-8 BLOB is healed to
    /// canonical text before the orphan pass, then pairs with the
    /// preceding English receipt and deletes it. Preservation lock for
    /// the pairing outcome; the `typeof` assert mutant-kills removal of
    /// the blob heal (the row would stay a BLOB).
    #[test]
    fn orphan_pass_pairs_pending_blob_json_twin() {
        let c = migrated();
        insert(&c, Some("Chat.log:100"), None, None);
        insert_blob_line(&c, b"Chat.log:200", Some("{\"json_twin\":true}"));
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let total: i64 = c
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 1);
        let (kind, line, json): (String, String, Option<i64>) = c
            .query_row(
                "SELECT typeof(source_line_id), hex(source_line_id), twin_json
                   FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            kind, "text",
            "blob heal rewrote the pending twin id as text"
        );
        assert_eq!(line, "436861742E6C6F673A323030");
        assert_eq!(json, Some(1));
    }

    /// English-candidate blob receipt after the TODO 252 heal: an English
    /// receipt whose `source_line_id` is a valid-UTF-8 BLOB is healed to
    /// canonical text before the orphan pass, so it pairs with the
    /// following pending JSON twin and is deleted. Preservation lock for
    /// the pairing outcome (pre-heal this pinned `utf8_marker`'s Blob arm,
    /// which the heal now makes unreachable for parseable ids here).
    #[test]
    fn orphan_pass_pairs_blob_english_receipt() {
        let c = migrated();
        insert_blob_line(&c, b"Chat.log:100", None);
        insert(&c, Some("Chat.log:200"), Some("{\"json_twin\":true}"), None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let total: i64 = c
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 1);
        let line: String = c
            .query_row("SELECT source_line_id FROM item_transactions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(line, "Chat.log:200");
    }

    /// Fail-closed pin for the orphan pass's offset collection: a same-key
    /// row whose marker is present but undecodable (0xFF blob) is evidence
    /// the pass cannot see, so the whole key group must be skipped — the
    /// live collector (`collect_same_key_offsets`) fails closed the same
    /// way. Pre-fix the blocker was treated as absent and the English row
    /// was paired around it and DELETED.
    /// Mutant: unreadable offset markers skipped as absent -> only the
    /// `f:200` row remains.
    #[test]
    fn orphan_pass_skips_group_with_undecodable_offset_marker() {
        let c = migrated();
        insert(&c, Some("f:100"), None, None); // orphan English
        insert(&c, Some("f:200"), Some("{\"json_twin\":true}"), None); // pending JSON
        insert_blob_line(&c, &[0xFF], None); // same-key blocker, unreadable id
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let total: i64 = c
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 3);
        let english: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM item_transactions WHERE source_line_id = 'f:100'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(english, 1);
    }

    /// Twin of the undecodable-marker pin for present-but-unparseable text:
    /// a `garbage` same-key offset must fail the group closed, not be
    /// skipped as absent.
    /// Mutant: unparseable offset markers skipped as absent -> the
    /// `garbage` row remains but `f:100` is deleted.
    #[test]
    fn orphan_pass_skips_group_with_unparseable_offset_marker() {
        let c = migrated();
        insert(&c, Some("f:100"), None, None); // orphan English
        insert(&c, Some("f:200"), Some("{\"json_twin\":true}"), None); // pending JSON
        insert(&c, Some("garbage"), None, Some(9)); // same-key blocker row
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(
            column(&c, "item_transactions"),
            vec!["f:100", "f:200", "garbage"]
        );
    }

    /// Mutant-killing pin for `THEN t.survey_use_id IS NULL` -> `THEN 1` in
    /// the pending-JSON survey filter: a pending JSON twin already tagged with
    /// a survey id must not pair with (and delete) an orphan English row.
    #[test]
    fn pending_json_with_survey_use_id_is_not_paired() {
        let c = migrated();
        insert(&c, Some("f:100"), None, None); // orphan English
        insert(
            &c,
            Some("f:200"),
            Some("{\"json_twin\":true,\"survey_use_id\":7}"),
            None,
        ); // pending JSON already used by a survey
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(column(&c, "item_transactions"), vec!["f:100", "f:200"]);
    }

    /// Mutant-killing pin for the `json_valid(source_details, 10)` flag in the
    /// generated twin-marker DDL: flag 10 validates JSONB deeply, flag 6 only
    /// superficially. This JSONB object holds a valid `json_twin` member
    /// followed by a malformed tail byte: under flag 6 the marker evaluates
    /// `json_extract` on it and the INSERT aborts; under flag 10 the CASE
    /// short-circuits and all three markers read NULL.
    #[test]
    fn generated_twin_markers_reject_superficial_jsonb() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                 id INTEGER PRIMARY KEY,
                 timestamp TEXT, character_name TEXT, server_name TEXT,
                 item_name TEXT, quantity INTEGER, context TEXT, source TEXT,
                 from_name TEXT, from_entity_id INTEGER, source_line_id TEXT,
                 source_details BLOB, survey_use_id INTEGER
             );",
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        // JSONB object declaring 12 payload bytes: the valid `json_twin: true`
        // pair (11 bytes) plus a 0x03 int with no payload.
        let mut blob = vec![0xCC, 0x0C, 0x79];
        blob.extend_from_slice(b"json_twin");
        blob.extend_from_slice(&[0x01, 0x03]);
        c.execute(
            "INSERT INTO item_transactions (source_details) VALUES (?1)",
            rusqlite::params![blob],
        )
        .unwrap();
        let (json, claimed, english): (Option<i64>, Option<String>, Option<String>) = c
            .query_row(
                "SELECT twin_json, twin_claimed_by, twin_english_claimed_by
                   FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((json, claimed, english), (None, None, None));
    }

    /// Marker truthiness + erased-null sentinel (TODO 237/242): only a
    /// JSON `true` twin_json counts as pending (0/false read NULL, so
    /// `twin_json IS NOT NULL` candidate filters mean truly pending);
    /// a present-but-null claimed_by reads as the empty sentinel (the
    /// collector fails closed on it) while an absent key reads NULL.
    /// Duplicate keys stay first-wins for extract (producers never emit
    /// them — every marker write is json_set on a fresh object), pinned
    /// here as the accepted corrupt-only shape.
    #[test]
    fn generated_markers_require_true_and_sentinel_present_null() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                 id INTEGER PRIMARY KEY,
                 timestamp TEXT, character_name TEXT, server_name TEXT,
                 item_name TEXT, quantity INTEGER, context TEXT, source TEXT,
                 from_name TEXT, from_entity_id INTEGER, source_line_id TEXT,
                 source_details BLOB, survey_use_id INTEGER
             );",
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        for details in [
            "{\"json_twin\":0}",
            "{\"json_twin\":false}",
            "{\"json_twin\":true}",
            "{\"claimed_by\":null}",
            "{\"english_claimed_by\":null}",
            "{\"json_twin\":true,\"json_twin\":true}",
            "{}",
        ] {
            c.execute(
                "INSERT INTO item_transactions (source_details) VALUES (?1)",
                [details],
            )
            .unwrap();
        }
        let mut stmt = c
            .prepare(
                "SELECT twin_json, twin_claimed_by, twin_english_claimed_by
                 FROM item_transactions ORDER BY id",
            )
            .unwrap();
        let rows: Vec<(Option<i64>, Option<String>, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            rows,
            vec![
                (None, None, None),
                (None, None, None),
                (Some(1), None, None),
                (None, Some(String::new()), None),
                (None, None, Some(String::new())),
                (Some(1), None, None),
                (None, None, None),
            ]
        );
    }

    /// Mutant-killing pin for the `json_valid(source_details, 10)` flag in
    /// `migration_v112_collapse_orphaned_loot_twins`'s DDL: this JSONB object's first member
    /// is a valid `survey_use_id: 7` pair followed by a malformed tail byte.
    /// Flag 6 accepts it superficially and the marker reads 7; flag 10 rejects
    /// it deeply and the marker reads NULL.
    #[test]
    fn survey_use_id_rejects_superficial_jsonb() {
        // Migrated schema: V112's inline rebuild already installed the
        // json_valid-guarded generated column.
        let c = migrated();
        // JSONB object declaring 18 payload bytes: the valid
        // `survey_use_id: 7` pair (17 bytes) plus a 0x03 int with no payload.
        let mut blob = vec![0xCC, 0x12, 0xC7, 0x0D];
        blob.extend_from_slice(b"survey_use_id");
        blob.extend_from_slice(&[0x13, 0x37, 0x03]);
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', ?2)",
            rusqlite::params![TS, blob],
        )
        .unwrap();
        let survey_use_id: Option<i64> = c
            .query_row("SELECT survey_use_id FROM item_transactions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(survey_use_id, None);
    }

    /// Whitespace normalization (TODO 54): padded `user_characters` rows
    /// merge onto their trimmed identity — the clean row wins the key,
    /// `source` sticks to `'report'`, `is_active` ORs, login/report times
    /// take the max — and a padded-only identity is trimmed in place.
    #[test]
    fn v112_normalizes_padded_user_character_rows() {
        let c = migrated();
        c.execute(
            "INSERT INTO user_characters (character_name, server_name, source, is_active, last_login_time, updated_at)
             VALUES ('Alice', 'Dreva', 'manual', 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO user_characters (character_name, server_name, source, is_active, last_login_time, updated_at)
             VALUES (' Alice ', '\tDreva\n', 'report', 1, '2026-02-01 00:00:00', '2026-03-01 00:00:00')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO user_characters (character_name, server_name, source)
             VALUES ('Bob', ' Zoltan ', 'manual')",
            [],
        )
        .unwrap();
        // Whitespace-only and placeholder names delete outright (the v82
        // purge shape, extended to tabs/newlines) instead of surviving
        // trimmed-to-blank.
        c.execute(
            "INSERT INTO user_characters (character_name, server_name, source)
             VALUES ('\t', 'Dreva', 'manual')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO user_characters (character_name, server_name, source)
             VALUES (' ??? ', 'Dreva', 'manual')",
            [],
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let mut stmt = c
            .prepare(
                "SELECT character_name, server_name, source, is_active, last_login_time, updated_at
                 FROM user_characters ORDER BY character_name",
            )
            .unwrap();
        let rows: Vec<(String, String, String, i64, Option<String>, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(rows.len(), 2, "placeholder rows deleted: {rows:?}");
        assert_eq!(
            rows[0],
            (
                "Alice".to_string(),
                "Dreva".to_string(),
                "report".to_string(),
                1,
                Some("2026-02-01 00:00:00".to_string()),
                "2026-03-01 00:00:00".to_string()
            ),
            "merged row: newest updated_at wins the ordering tie-break"
        );
        assert_eq!(
            (
                rows[1].0.as_str(),
                rows[1].1.as_str(),
                rows[1].2.as_str(),
                rows[1].3,
                rows[1].4.as_deref()
            ),
            ("Bob", "Zoltan", "manual", 0, None)
        );
    }

    /// Whitespace normalization (TODO 54 + 253): padded snapshot rows trim
    /// in place; a padded duplicate of a clean snapshot at the same
    /// timestamp loses its row, but its items MERGE onto the kept row
    /// (reassigned `item_snapshot_id`) so divergent items under one
    /// timestamp survive, while exact duplicates (multiset over all
    /// payload columns) are absorbed to max(kept, loser) per payload:
    /// `SharedItem` clean 1x / padded 3x (surplus >= 2) ends at exactly
    /// 3x; `MajorItem` clean 2x / padded 1x (fewer-copy loser) ends at
    /// exactly 2x.
    /// Mutant-killing: deleting the loser's items (pre-253) drops
    /// `PaddedItem` and surplus copies; blind reassignment (pre-fix)
    /// yields 4x `SharedItem` + 3x `MajorItem`; letting reassigned
    /// surplus join the absorption budget (`pool.push`) yields 2x
    /// `SharedItem` (K + ceil((L-K)/2) instead of max(K,L)).
    #[test]
    fn v112_normalizes_padded_snapshot_rows() {
        let c = migrated();
        c.execute(
            "INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 100, '{}')",
            [],
        )
        .unwrap();
        let clean_id = c.last_insert_rowid();
        c.execute(
            "INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name)
             VALUES (?1, 3, 1, 'CleanItem')",
            [clean_id],
        )
        .unwrap();
        c.execute(
            "INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name)
             VALUES (?1, 5, 3, 'SharedItem')",
            [clean_id],
        )
        .unwrap();
        for _ in 0..2 {
            c.execute(
                "INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name)
                 VALUES (?1, 6, 1, 'MajorItem')",
                [clean_id],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (' Alice ', ' Dreva ', 100, '{}')",
            [],
        )
        .unwrap();
        let padded_id = c.last_insert_rowid();
        c.execute(
            "INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name)
             VALUES (?1, 4, 1, 'PaddedItem')",
            [padded_id],
        )
        .unwrap();
        for _ in 0..3 {
            c.execute(
                "INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name)
                 VALUES (?1, 5, 3, 'SharedItem')",
                [padded_id],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO character_snapshot_items (item_snapshot_id, type_id, stack_size, item_name)
             VALUES (?1, 6, 1, 'MajorItem')",
            [padded_id],
        )
        .unwrap();
        c.execute(
            "INSERT INTO character_item_snapshots (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('\tBob', 'Zoltan\t', 200, '{}')",
            [],
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let mut stmt = c
            .prepare(
                "SELECT character_name, server_name, CAST(snapshot_timestamp AS TEXT)
                 FROM character_item_snapshots ORDER BY snapshot_timestamp, id",
            )
            .unwrap();
        let rows: Vec<(String, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                ("Alice".to_string(), "Dreva".to_string(), "100".to_string()),
                ("Bob".to_string(), "Zoltan".to_string(), "200".to_string()),
            ]
        );
        let items: Vec<(String, i64)> = {
            let mut stmt = c
                .prepare(
                    "SELECT item_name, item_snapshot_id FROM character_snapshot_items ORDER BY id",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(
            items,
            vec![
                ("CleanItem".to_string(), clean_id),
                ("SharedItem".to_string(), clean_id),
                ("MajorItem".to_string(), clean_id),
                ("MajorItem".to_string(), clean_id),
                ("PaddedItem".to_string(), clean_id),
                ("SharedItem".to_string(), clean_id),
                ("SharedItem".to_string(), clean_id),
            ],
            "divergent items survive; identical items absorb to max(kept, loser) count \
             (Shared 1v3 -> 3, Major 2v1 -> 2)"
        );
    }

    /// Legacy whitespace heal (TODO 263): padded pairs canonicalize first
    /// (copies may carry the padding), then every parseable stored id and
    /// marker rewrites to canonical `file:offset` form; unparseable ids
    /// stay untouched.
    #[test]
    fn v112_canonicalizes_padded_twin_line_ids() {
        let c = migrated();
        insert(
            &c,
            Some(" Chat.log:160 "),
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log: 100\"}"),
            None,
        );
        insert(&c, Some("Chat.log:0300"), None, Some(42));
        insert(&c, Some("garbage"), None, Some(7));
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        assert_eq!(
            column(&c, "item_transactions"),
            vec!["Chat.log:100", "Chat.log:300", "garbage"]
        );
        let claimed: Option<String> = c
            .query_row(
                "SELECT twin_claimed_by FROM item_transactions WHERE source_line_id = 'Chat.log:100'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(claimed.as_deref(), Some("Chat.log:160"));
    }

    /// Blob-stored twin heal (TODO 252): a padded BLOB-stored id and an
    /// already-canonical BLOB-stored id both rewrite to canonical TEXT
    /// and then match verbatim SQL identity filters; an undecodable BLOB
    /// stays untouched.
    /// Mutant-killing: remove the blob heal (or make it conditional on
    /// `canon != decoded`) -> the padded row stays a BLOB (typeof assert
    /// and verbatim count fail) and/or the canonical row stays a BLOB.
    #[test]
    fn v112_heals_blob_stored_padded_twin_line_id_to_text() {
        let c = migrated();
        insert_blob_line(
            &c,
            b" Chat.log:0100 ",
            Some("{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:050\"}"),
        );
        insert_blob_line(&c, b"Chat.log:300", None);
        insert_blob_line(&c, &[0xFF], None);
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        for (sid, want) in [("Chat.log:100", 1i64), ("Chat.log:300", 1i64)] {
            let (kind, count): (String, i64) = c
                .query_row(
                    "SELECT typeof(source_line_id),
                            (SELECT COUNT(*) FROM item_transactions
                             WHERE source_line_id = ?1)
                     FROM item_transactions WHERE source_line_id = ?1",
                    [sid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!(kind, "text", "{sid} healed to text storage");
            assert_eq!(count, want, "{sid} matches verbatim SQL identity filter");
        }
        let undecodable: (String, String) = c
            .query_row(
                "SELECT typeof(source_line_id), hex(source_line_id)
                 FROM item_transactions WHERE typeof(source_line_id) = 'blob'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(undecodable, ("blob".to_string(), "FF".to_string()));
        let english: Option<String> = c
            .query_row(
                "SELECT twin_english_claimed_by FROM item_transactions
                 WHERE source_line_id = 'Chat.log:100'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(english.as_deref(), Some("Chat.log:50"));
    }

    /// Sibling-ledger heal (TODO 262 follow-up, Stage B P2): the V112
    /// padded-id heal extends to favor_events / quest_accepts /
    /// council_events — their COALESCE unique indexes and seen-guards
    /// compare the canonical form the dispatch arms now write, so a
    /// padded legacy row would duplicate on rescan instead of collapsing.
    /// Collision groups keep the first row, padded-only rows trim in place.
    #[test]
    fn v112_heals_padded_sibling_ledger_ids() {
        let c = migrated();
        // favor_events: canonical + padded duplicate (same key) + padded-only.
        for (npc, sid) in [
            ("NPC_A", "Chat.log:100"),
            ("NPC_A", " Chat.log:0100 "),
            ("NPC_B", " Chat.log:0200 "),
        ] {
            c.execute(
                "INSERT INTO favor_events (character_name, server_name, npc_key, timestamp, delta, source_line_id)
                 VALUES ('Alice', 'Dreva', ?1, '2026-01-01 00:00:00', 5.0, ?2)",
                rusqlite::params![npc, sid],
            )
            .unwrap();
        }
        // quest_accepts: padded-only + collision pair whose keeper has a
        // NULL name — the deleted duplicate's resolved name must survive
        // (quest_name is the one payload column outside the unique key).
        for (sid, qname) in [
            (" quest.log:007", Some("Q")),
            ("quest.log:8", None),
            ("quest.log:08", Some("Named")),
        ] {
            c.execute(
                "INSERT INTO quest_accepts (character_name, server_name, accepted_at, quest_id, quest_name, source_line_id)
                 VALUES ('Alice', 'Dreva', '2026-01-01 00:00:00', 7, ?2, ?1)",
                rusqlite::params![sid, qname],
            )
            .unwrap();
        }
        // council_events: padded-only coins row.
        c.execute(
            "INSERT INTO council_events (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Alice', 'Dreva', '2026-01-01 00:00:00', 10, 'coins_looted', ' council.log:0300 ')",
            [],
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let favor_ids: Vec<String> = {
            let mut stmt = c
                .prepare(
                    "SELECT npc_key || '=' || source_line_id FROM favor_events ORDER BY npc_key",
                )
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            favor_ids,
            vec![
                "NPC_A=Chat.log:100".to_string(),
                "NPC_B=Chat.log:200".to_string()
            ],
            "favor: collision deleted, padded-only trimmed"
        );
        let quest_ids: Vec<String> = {
            let mut stmt = c
                .prepare("SELECT source_line_id FROM quest_accepts ORDER BY source_line_id")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            quest_ids,
            vec!["quest.log:7".to_string(), "quest.log:8".to_string()],
            "quest: padded-only trimmed, collision deleted"
        );
        let kept_name: Option<String> = c
            .query_row(
                "SELECT quest_name FROM quest_accepts WHERE source_line_id = 'quest.log:8'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            kept_name.as_deref(),
            Some("Named"),
            "quest_name preserved from deleted collision duplicate"
        );
        let council_id: String = c
            .query_row("SELECT source_line_id FROM council_events", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(council_id, "council.log:300");
    }

    /// Invalid-UTF-8 payload round-trip (TODO 230): a JSONB string
    /// member carrying 0xFF passes `json_valid(...,10)` and survives
    /// V112 canonicalization's `json_set` rewrite byte-for-byte, while
    /// the marker members stay readable. Documents the SQLite
    /// validator limit: flag 10 cannot express payload-UTF-8 validity,
    /// so preservation (not rejection) is the contract — every
    /// production marker read decodes via `utf8_marker` and fails
    /// closed on undecodable values instead of trusting the bytes.
    #[test]
    fn v112_canonicalization_preserves_invalid_utf8_payload_bytes() {
        let c = migrated();
        let blob: Vec<u8> = c
            .query_row(
                "SELECT jsonb('{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\",\"s\":\"aaaa\"}')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let mut bad = blob.clone();
        let pos = bad.iter().rposition(|b| *b == b'a').expect("payload byte");
        bad[pos] = 0xFF;
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', NULL, 'Chat.log:160', ?2)",
            rusqlite::params![TS, bad],
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let (sid, claimed, hex): (String, Option<String>, String) = c
            .query_row(
                "SELECT source_line_id, twin_claimed_by, hex(CAST(json(source_details) AS BLOB))
                 FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(sid, "Chat.log:100");
        assert_eq!(claimed.as_deref(), Some("Chat.log:160"));
        assert!(hex.contains("FF"), "0xFF payload byte preserved: {hex}");
    }

    /// Sentinel-copy pin (TODO 237 follow-up): a present-null
    /// `english_claimed_by` now reads as the '' sentinel, which must
    /// NOT satisfy canonicalization's `IS NOT NULL` copy into
    /// `source_line_id` (that would permanently poison the row with
    /// the stored form dispatch forbids). The row stays pending.
    #[test]
    fn canonicalization_skips_present_null_english_marker() {
        let c = migrated();
        insert(
            &c,
            Some("f:160"),
            Some("{\"json_twin\":true,\"english_claimed_by\":null}"),
            None,
        );
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let (sid, pending): (Option<String>, Option<i64>) = c
            .query_row(
                "SELECT source_line_id, twin_json FROM item_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            sid.as_deref(),
            Some("f:160"),
            "sentinel never copied into source_line_id"
        );
        assert_eq!(pending, Some(1), "row stays pending");
    }

    /// Pending-side corruption (TODO 245): a flipped byte renaming the
    /// pending row's `english_claimed_by` member reads unclaimed at SQL
    /// level and would pair + delete its English twin. The orphan pass
    /// deep-validates pending rows too and keeps both.
    #[test]
    fn orphan_pass_keeps_english_of_corrupted_pending_row() {
        let c = migrated();
        let blob: Vec<u8> = c
            .query_row(
                "SELECT jsonb('{\"json_twin\":true,\"english_claimed_by\":\"Chat.log:100\"}')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let mut bad = blob.clone();
        let key = b"english_claimed_by";
        let pos = bad
            .windows(key.len())
            .position(|w| w == key)
            .expect("member name present");
        bad[pos + 2] = 0xFF;
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, from_entity_id, source_line_id, source_details)
             VALUES (?1, 'Alice', 'Dreva', 'Toxic Sludge', 1, 'loot',
                     'chat_status', NULL, 'f:200', ?2)",
            rusqlite::params![TS, bad],
        )
        .unwrap();
        insert(&c, Some("f:100"), None, None); // orphan English (different key stamp? same key cols via insert helper)
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let mut survivors = column(&c, "item_transactions");
        survivors.sort();
        assert_eq!(
            survivors,
            vec!["f:100", "f:200"],
            "corrupted pending row cannot pair off its English twin"
        );
    }

    /// Heal placement pin: the sibling-ledger heal runs even when
    /// `item_transactions` is absent (minimal fixture with only
    /// favor_events) — it must not sit behind the has_table early return.
    #[test]
    fn v112_heals_sibling_ledgers_without_item_transactions() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE favor_events (
                character_name TEXT NOT NULL, server_name TEXT NOT NULL,
                npc_key TEXT NOT NULL, timestamp TEXT NOT NULL,
                delta REAL NOT NULL, source_line_id TEXT);
             CREATE UNIQUE INDEX idx_favor_events_line
                ON favor_events(character_name, server_name, npc_key, timestamp, delta,
                                COALESCE(source_line_id, ''));",
        )
        .unwrap();
        c.execute(
            "INSERT INTO favor_events (character_name, server_name, npc_key, timestamp, delta, source_line_id)
             VALUES ('Alice', 'Dreva', 'NPC_A', '2026-01-01 00:00:00', 5.0, ' Chat.log:0100 ')",
            [],
        )
        .unwrap();
        migration_v112_collapse_orphaned_loot_twins(&c).unwrap();
        let sid: String = c
            .query_row("SELECT source_line_id FROM favor_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sid, "Chat.log:100");
    }
}
