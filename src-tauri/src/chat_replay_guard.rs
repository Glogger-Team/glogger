//! Dataset-scale chat replay guard: the only session-scale accumulation check
//! on the surviving chat ingestion path.
//!
//! The deleted `survey/replay_tests.rs` drove the dead `PlayerEvent` pipeline,
//! so this guard rebuilds only its chat half: the compact full-session fixture
//! `test_data/chat_replay_guard_session.log` (hand-recorded ground truth in
//! its header) replays through the real parse+dispatch path
//! (`parse_chat_line` → [`dispatch_chat_message`]) on a fresh migrated DB,
//! then asserts receipt counts and tallies equal ground truth — no
//! double-count on English/JSON twins, no cross-session bleed (identical
//! same-second English lines are distinct receipts by line identity) — and
//! that a second full pass in live mode (replay-equivalent) converges
//! without new ledger rows or staging (the wallet accumulator re-accrues
//! by design — see the currency note below). A scan pass is pinned too: on the converged
//! DB it asserts no new hero staging, but scan mode may retention-skip old
//! entity-less receipts, so it does not prove replay.
//!
//! Fixture timestamps go through the production conversion (login timezone
//! offset applied, event stamps UTC, `local_ts` the pre-conversion wall
//! clock), so the wallet anchor is a UTC literal. Pass 2 counts currency:
//! the ledger converges but the accumulator re-accrues by design (the
//! documented double-accrue limit), so the wallet assert expects exactly
//! twice the pass-1 delta. A JSON-first sub-pass
//! (`session_scale_replay_converges_json_first`) replays the same session
//! with `[JSON:AddItem]` arrival reversed ahead of its English twins,
//! reaching the consume arm and multi-candidate pairing the physical
//! English-first order cannot. Further sub-passes desync arrival from
//! offset order on each arm (TODO 254/255): JSON-first-shuffled and
//! English-first-shuffled reverse one side's arrival, and a dropped-twin
//! variant removes one `[JSON:AddItem]` line so adjacency — not FIFO —
//! decides the survivor's claim.

#[cfg(test)]
mod tests {
    use crate::arena_parser::ArenaTracker;
    use crate::cdn_commands::GameDataState;
    use crate::chat_combat_parser::ChatCombatEvent;
    use crate::chat_parser::{ChatMessage, parse_chat_line, parse_chat_login_line};
    use crate::chat_status_dispatch::{
        DispatchCtx, DispatchIdentity, DispatchState, dispatch_chat_message,
    };
    use crate::chat_status_parser::{ChatStatusEvent, parse_status_message};
    use crate::db::{DbPool, init_pool};
    use std::collections::HashMap;

    const HERO: (&str, &str) = ("GuardHero", "Dreva");
    const ALT: (&str, &str) = ("OtherAlt", "OtherAltServer");

    fn test_pool() -> (DbPool, std::path::PathBuf) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "glogger_replay_guard_test_{}_{nanos}_{n}.db",
            std::process::id()
        ));
        let pool = init_pool(path.clone(), None).expect("init pool");
        (pool, path)
    }

    fn game_data() -> GameDataState {
        std::sync::Arc::new(tauri::async_runtime::RwLock::new(
            crate::game_data::GameData::empty(),
        ))
    }

    fn seed_skill(gd: &GameDataState, name: &str, sid: u32) {
        let mut g = gd.blocking_write();
        g.skills.insert(
            sid,
            crate::game_data::SkillInfo {
                id: sid,
                name: name.to_string(),
                internal_name: name.to_string(),
                description: None,
                icon_id: None,
                xp_table: None,
                keywords: vec![],
                combat: None,
                max_bonus_levels: None,
                parents: vec![],
                advancement_table: None,
                guest_level_cap: None,
                hide_when_zero: None,
                advancement_hints: None,
                rewards: None,
                reports: None,
                raw_json: serde_json::Value::Null,
            },
        );
        g.skill_name_index.insert(name.to_string(), sid);
    }

    #[derive(Clone)]
    struct SessionLine {
        line_id: String,
        local_ts: String,
        msg: ChatMessage,
        identity: Option<DispatchIdentity>,
    }

    /// Parse the fixture into dispatch-ready lines, tracking the login-marker
    /// session identity exactly like the watcher poll does (markers switch
    /// the attribution; marker lines themselves are never dispatched).
    /// Timestamps mirror the coordinator drain production-faithfully
    /// (`coordinator.rs` chat drain): `local_ts` is the pre-conversion local
    /// wall clock (`format_db_timestamp` of the parsed stamp, the value
    /// Combat Wisdom / arena / poop dedup keys on), and `msg.timestamp` is
    /// UTC-converted with the login line's timezone offset before dispatch,
    /// so event stamps (`CoinsLooted.timestamp`, item timestamps) are UTC
    /// as production writes them. (Offset sourcing differs in one corner:
    /// the coordinator snapshots the settings offset once per batch, this
    /// fixture applies it per login line — equivalent here, where every
    /// login is -05:00 and the first line is a login.) The wallet anchor
    /// in the tests is therefore a UTC literal for the same instant.
    fn parse_fixture() -> Vec<SessionLine> {
        let fixture = include_str!("../../test_data/chat_replay_guard_session.log");
        let mut out = Vec::new();
        let mut identity: Option<DispatchIdentity> = None;
        let mut tz_offset: i32 = 0;
        for (n, raw) in fixture.lines().enumerate() {
            let line = raw.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(info) = parse_chat_login_line(line) {
                if let Some(offset) = info.timezone_offset_seconds {
                    tz_offset = offset;
                }
                identity = Some(DispatchIdentity {
                    character: info.character_name,
                    server: info.server_name,
                });
                continue;
            }
            let mut msg =
                parse_chat_line(line).unwrap_or_else(|| panic!("fixture line must parse: {line}"));
            let local_ts = crate::time_utils::format_db_timestamp(msg.timestamp);
            msg.timestamp = crate::parsers::chat_local_to_utc(msg.timestamp, tz_offset);
            out.push(SessionLine {
                line_id: format!("Chat.log:{}", n + 1),
                local_ts,
                msg,
                identity: identity.clone(),
            });
        }
        assert!(!out.is_empty(), "fixture parsed zero dispatch lines");
        out
    }

    struct PassTotals {
        staged_pushes: usize,
        staged_qty: u32,
        alt_staged: usize,
        xp_events: u32,
        xp_sum: u32,
        levelups: u32,
        prodigy_events: u32,
        prodigy_sum: u32,
    }

    fn dispatch_pass(
        pool: &DbPool,
        gd: &GameDataState,
        lines: &[SessionLine],
        is_scan: bool,
        count_currency: bool,
    ) -> PassTotals {
        let mut arena = ArenaTracker::new();
        let mut dmg: Vec<ChatCombatEvent> = Vec::new();
        let mut totals = PassTotals {
            staged_pushes: 0,
            staged_qty: 0,
            alt_staged: 0,
            xp_events: 0,
            xp_sum: 0,
            levelups: 0,
            prodigy_events: 0,
            prodigy_sum: 0,
        };
        for line in lines {
            let mut st = DispatchState {
                arena_tracker: &mut arena,
                recent_damage: &mut dmg,
                current_area: None,
                count_currency,
            };
            let outcome = dispatch_chat_message(
                DispatchCtx {
                    db: pool,
                    game_data: gd,
                    identity: line.identity.as_ref(),
                    msg: &line.msg,
                    local_ts: &line.local_ts,
                    watch_rules: &[],
                    auto_watch_rules: &[],
                    // Real per-line identity: the guard must exercise the
                    // same line-id paths as production.
                    source_line_id: Some(line.line_id.clone()),
                    is_scan,
                    is_live: !is_scan,
                },
                None,
                &mut st,
            );
            if line
                .identity
                .as_ref()
                .is_some_and(|id| id.character == HERO.0)
            {
                totals.staged_pushes += outcome.staged_gains.len();
                totals.staged_qty += outcome.staged_gains.iter().map(|(_, q)| *q).sum::<u32>();
            } else {
                totals.alt_staged += outcome.staged_gains.len();
            }
            match &outcome.chat_status_event {
                Some(ChatStatusEvent::XpGained { amount, .. }) => {
                    totals.xp_events += 1;
                    totals.xp_sum += *amount;
                }
                Some(ChatStatusEvent::LevelUp { .. }) => totals.levelups += 1,
                Some(ChatStatusEvent::ProdigyXpGained { amount, .. }) => {
                    totals.prodigy_events += 1;
                    totals.prodigy_sum += *amount;
                }
                _ => {}
            }
        }
        totals
    }

    fn ledger_rows(pool: &DbPool, character: &str, server: &str) -> i64 {
        let conn = pool.get_write().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM item_transactions
             WHERE character_name = ?1 AND server_name = ?2 AND source = 'chat_status'",
            rusqlite::params![character, server],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn ledger_qty(pool: &DbPool) -> HashMap<String, i64> {
        let conn = pool.get_write().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT item_name, SUM(quantity) FROM item_transactions
                 WHERE character_name = 'GuardHero' AND server_name = 'Dreva'
                   AND source = 'chat_status' GROUP BY item_name",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    fn currency_delta(pool: &DbPool, character: &str, server: &str) -> Option<i64> {
        let conn = pool.get_write().unwrap();
        conn.query_row(
            "SELECT delta_since FROM currency_estimate
             WHERE character_name = ?1 AND server_name = ?2 AND currency_name = 'GOLD'",
            rusqlite::params![character, server],
            |r| r.get(0),
        )
        .ok()
    }

    fn council_rows(pool: &DbPool, character: &str, server: &str) -> i64 {
        let conn = pool.get_write().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM council_events
             WHERE character_name = ?1 AND server_name = ?2",
            rusqlite::params![character, server],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// `quest_completions` rows for one identity as
    /// (completed_at, quest_id, quest_name, source_line_id), stable order.
    #[allow(clippy::type_complexity)]
    fn quest_completion_rows(
        pool: &DbPool,
        character: &str,
        server: &str,
    ) -> Vec<(String, i64, Option<String>, Option<String>)> {
        let conn = pool.get_write().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT completed_at, quest_id, quest_name, source_line_id
                 FROM quest_completions
                 WHERE character_name = ?1 AND server_name = ?2
                 ORDER BY completed_at, quest_id, source_line_id",
            )
            .unwrap();
        stmt.query_map(rusqlite::params![character, server], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    }

    /// Quest-ledger ground truth for the fixture (TODO backlog from PR
    /// #622): exactly one completion — Session A's `CompleteQuest` line
    /// (fixture line 61, quest 10052). `completed_at` is the UTC stamp
    /// (local 2026-12-17 21:41:36 at the -05:00 login offset); the name
    /// stays NULL because the guard's GameData is empty and 10052 has no
    /// daily-fallback entry, so the row is id-only. The alt session has
    /// no completion lines. Called after pass 1 and again after replay
    /// (and scan) so convergence — not just recording — is owned here,
    /// not only by the dispatch unit tests.
    fn assert_quest_completions(pool: &DbPool) {
        assert_eq!(
            quest_completion_rows(pool, HERO.0, HERO.1),
            vec![(
                "2026-12-18 02:41:36".to_string(),
                10052,
                None,
                Some("Chat.log:61".to_string()),
            )],
            "hero quest completions (exact row, line identity)"
        );
        assert!(
            quest_completion_rows(pool, ALT.0, ALT.1).is_empty(),
            "alt has no quest completions"
        );
    }

    fn skill_level_xp(pool: &DbPool, skill: &str) -> (i64, i64) {
        let conn = pool.get_write().unwrap();
        conn.query_row(
            "SELECT level, xp FROM game_state_skills
             WHERE character_name = 'GuardHero' AND server_name = 'Dreva' AND skill_name = ?1",
            rusqlite::params![skill],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    /// Hand-recorded ground truth for the hero tallies (fixture header),
    /// shared by the English-first and JSON-first guards so both orders
    /// assert against the one recorded session.
    fn expected_hero_qty() -> HashMap<String, i64> {
        [
            ("Cedar Wood", 13),
            ("Spruce Wood", 11),
            ("Maple Wood", 12),
            ("Gigantic Coin Sack", 20),
            ("Giant Spider Leg", 3),
            ("Oak Wood", 9),
            ("Spider Egg", 1),
            ("Spiderweb", 3),
            ("Eyestalk", 1),
            ("Bovine Amulet of the Rugged Traveler", 1),
            ("Grass", 272),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    }

    /// Entity-bearing twins collapse to one stamped row with the looted-from
    /// attribution intact. Shared by both arrival orders: the JSON-first
    /// consume rewrite must preserve `from_name`/`from_entity_id` exactly as
    /// the English-first claim stamp does.
    fn assert_entity_twins(pool: &DbPool) {
        for (twin, from_name, from_entity, qty) in [
            ("Giant Spider Leg", "Black Widow Spider", 158025, 3),
            ("Spider Egg", "Black Widow Spider", 156410, 1),
            ("Spiderweb", "Black Widow Spider", 158873, 1),
            ("Spiderweb", "Black Widow Spider", 100552, 2),
            ("Eyestalk", "Dark Gazer", 2145356, 1),
            (
                "Bovine Amulet of the Rugged Traveler",
                "Dark Gazer",
                2145356,
                1,
            ),
        ] {
            let conn = pool.get_write().unwrap();
            let (n, name, entity): (i64, Option<String>, Option<i64>) = conn
                .query_row(
                    "SELECT COUNT(*), MAX(from_name), MAX(from_entity_id) FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'
                       AND item_name = ?1 AND from_entity_id = ?2 AND quantity = ?3
                       AND source = 'chat_status'",
                    rusqlite::params![twin, from_entity, qty],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(n, 1, "{twin}@{from_entity} x{qty} collapses to one row");
            assert_eq!(name.as_deref(), Some(from_name));
            assert_eq!(entity, Some(from_entity));
        }
    }

    /// Exact claimed-pair ground truth (TODO 214): in the recorded session
    /// every `[JSON:AddItem]` line immediately follows its English twin, so
    /// expected survivors carry `(english_line_id, json_line_id)` pairs
    /// derived by adjacency. A pairing swap between same-key receipts
    /// (Grass x53 twice at one stamp) changes this set while every tally
    /// stays green — counts alone cannot see it.
    fn assert_claimed_pairs(pool: &DbPool) {
        assert_claimed_pairs_excluding(pool, None);
    }

    /// `assert_claimed_pairs` with one JSON line excluded from the expected
    /// set — the dropped-twin guard (TODO 255) dispatches that JSON line's
    /// English survivor without its twin, so its pair must be absent while
    /// every other derived pair stays exact.
    fn assert_claimed_pairs_excluding(pool: &DbPool, excluded_json_line_id: Option<&str>) {
        let mut expected: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        let lines = parse_fixture();
        for pair in lines.windows(2) {
            let [english, json] = pair else { continue };
            if json.msg.json_type.as_deref() == Some("AddItem") {
                // Derivation guard: the predecessor must be the English
                // gained-item twin itself — a fixture edit inserting an
                // unrelated line between twins must fail here loudly
                // instead of deriving a wrong expected set (TODO 214).
                assert!(
                    matches!(
                        parse_status_message(&english.msg),
                        Some(ChatStatusEvent::ItemGained { .. })
                    ),
                    "AddItem predecessor {} is not an English gained-item line",
                    english.line_id
                );
                if Some(json.line_id.as_str()) != excluded_json_line_id {
                    expected.insert((english.line_id.clone(), json.line_id.clone()));
                }
            }
        }
        assert_eq!(
            expected.len(),
            57 - usize::from(excluded_json_line_id.is_some()),
            "adjacency derivation covers every hero receipt (TODO 214)"
        );
        let conn = pool.get_write().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT source_line_id, json_extract(source_details, '$.claimed_by')
             FROM item_transactions
             WHERE character_name = 'GuardHero' AND server_name = 'Dreva'
               AND json_extract(source_details, '$.claimed_by') IS NOT NULL",
            )
            .unwrap();
        let actual: std::collections::HashSet<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(actual, expected, "exact claimed pairs (swap-sensitive)");
    }

    /// Out-of-order arrival for the JSON-first guard: every `[JSON:AddItem]`
    /// line dispatched before all other lines, each side keeping its
    /// original relative order. Physical offsets still pair English-before-
    /// JSON per pickup, but arrival is reversed, so JSON receipts insert
    /// pending rows and the English lines consume them (the consume arm the
    /// English-first fixture can never reach), including same-second
    /// multi-candidate keys (Grass x53 twice at one stamp) where pairing
    /// must pick by offset adjacency, not by arrival.
    fn json_first_order(lines: &[SessionLine]) -> Vec<SessionLine> {
        let mut out: Vec<SessionLine> = lines
            .iter()
            .filter(|l| l.msg.json_type.as_deref() == Some("AddItem"))
            .cloned()
            .collect();
        out.extend(
            lines
                .iter()
                .filter(|l| l.msg.json_type.as_deref() != Some("AddItem"))
                .cloned(),
        );
        out
    }

    /// JSON-first with JSON-side arrival reversed (TODO 254): the plain
    /// partition leaves arrival-FIFO coincident with offset-FIFO inside
    /// each side — exactly the coincidence a first-pending-rowid pairing
    /// mutant hides behind (the unshuffled JSON-first guard stays green
    /// under one). Reversing BOTH sides would preserve the coincidence
    /// (lockstep reversal still pairs FIFO-correctly), so only the JSON
    /// side reverses: pending JSON rows insert in descending offset
    /// order while English lines arrive ascending, and correct
    /// consume-arm pairing must come from offset adjacency alone.
    fn json_first_shuffled_order(lines: &[SessionLine]) -> Vec<SessionLine> {
        let mut json: Vec<SessionLine> = lines
            .iter()
            .filter(|l| l.msg.json_type.as_deref() == Some("AddItem"))
            .cloned()
            .collect();
        json.reverse();
        json.extend(
            lines
                .iter()
                .filter(|l| l.msg.json_type.as_deref() != Some("AddItem"))
                .cloned(),
        );
        json
    }

    /// English-first shuffled arrival (TODO 255): every non-`AddItem` line
    /// first in original order, then the `[JSON:AddItem]` side REVERSED —
    /// the mirror of `json_first_shuffled_order` for the claim arm. All
    /// English rows exist before the first JSON receipt arrives, and that
    /// side descends by offset, so a first-rowid/min-offset claim
    /// selection grabs the earliest unclaimed same-key English row
    /// instead of the adjacent twin; offset adjacency pairs correctly.
    /// (A last-rowid selection coincides here — descending arrival makes
    /// the latest remaining same-key English the true twin; see the
    /// TODO residual.) Reversing both sides
    /// would keep arrival-FIFO coincident with offset-FIFO (TODO 254
    /// note), so only the JSON side reverses.
    fn english_first_shuffled_order(lines: &[SessionLine]) -> Vec<SessionLine> {
        let mut out: Vec<SessionLine> = lines
            .iter()
            .filter(|l| l.msg.json_type.as_deref() != Some("AddItem"))
            .cloned()
            .collect();
        let mut json: Vec<SessionLine> = lines
            .iter()
            .filter(|l| l.msg.json_type.as_deref() == Some("AddItem"))
            .cloned()
            .collect();
        json.reverse();
        out.extend(json);
        out
    }

    /// JSON-first arrival with ONE twin dropped (TODO 255): the second of
    /// the two same-key Grass x53 pickups (one stamp, item, quantity) loses
    /// its `[JSON:AddItem]` line, and the two pickups' English lines swap
    /// arrival positions so the dropped pickup's English dispatches BEFORE
    /// its peer's. The peer's pending JSON is then the sole same-key
    /// candidate for the dropped English, but adjacency blocks the consume
    /// (the English offset sits after that JSON), leaving the dropped
    /// English an unclaimed single row; the peer English arriving later
    /// still consumes its own JSON. An offset-FIFO consume with no
    /// adjacency check would take the peer JSON for the dropped English.
    /// Returns the dispatch order plus `(dropped_english, dropped_json,
    /// peer_english, peer_json)` line ids.
    fn json_first_dropped_twin_order(
        lines: &[SessionLine],
    ) -> (Vec<SessionLine>, String, String, String, String) {
        let mut grass_pairs: Vec<(String, String)> = Vec::new();
        for pair in lines.windows(2) {
            let [english, json] = pair else { continue };
            if json.msg.json_type.as_deref() != Some("AddItem") {
                continue;
            }
            if matches!(
                parse_status_message(&english.msg),
                Some(ChatStatusEvent::ItemGained {
                    item_name,
                    quantity: 53,
                    ..
                }) if item_name == "Grass"
            ) {
                grass_pairs.push((english.line_id.clone(), json.line_id.clone()));
            }
        }
        assert_eq!(
            grass_pairs.len(),
            2,
            "fixture carries exactly the duplicated Grass x53 pair (TODO 255)"
        );
        let (peer_english, peer_json) = grass_pairs[0].clone();
        let (dropped_english, dropped_json) = grass_pairs[1].clone();
        let mut out = json_first_order(lines);
        out.retain(|l| l.line_id != dropped_json);
        let peer_idx = out
            .iter()
            .position(|l| l.line_id == peer_english)
            .expect("peer English line present");
        let dropped_idx = out
            .iter()
            .position(|l| l.line_id == dropped_english)
            .expect("dropped English line present");
        out.swap(peer_idx, dropped_idx);
        (out, dropped_english, dropped_json, peer_english, peer_json)
    }

    #[test]
    fn session_scale_chat_replay_converges() {
        let (pool, path) = test_pool();
        let gd = game_data();
        seed_skill(&gd, "Carpentry", 16);
        seed_skill(&gd, "Aberration Anatomy", 39);
        // Wallet anchor for the hero only, placed mid coin cluster so both
        // sides of the `> anchor_at` filter are exercised: only strictly newer
        // lines accrue. `anchor_at` is a UTC literal: the fixture's local
        // 16:20:42 stamp at the login offset (-05:00) converts to 21:20:42
        // UTC before dispatch (see `parse_fixture`), so the anchor names
        // that same instant in the convention production compares against.
        // The alt's councils line has no anchor row, so it moves no wallet
        // (it still writes its own event row).
        pool.get_write()
            .unwrap()
            .execute(
                "INSERT INTO currency_estimate
                    (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
                 VALUES ('GuardHero','Dreva','GOLD',1000,'2026-12-20 21:20:42',0)",
                [],
            )
            .unwrap();

        let lines = parse_fixture();

        // Pass 1: live-equivalent drain over the whole session.
        let first = dispatch_pass(&pool, &gd, &lines, false, true);

        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger rows");
        let qty = ledger_qty(&pool);
        let expected = expected_hero_qty();
        assert_eq!(qty, expected, "hero per-item tallies");
        assert_eq!(qty.values().sum::<i64>(), 346, "hero total gained quantity");
        assert_entity_twins(&pool);
        assert_eq!(first.staged_pushes, 57, "exactly-once staging");
        assert_eq!(first.staged_qty, 346, "staged quantity matches ledger");
        assert_eq!(first.alt_staged, 1, "alt session stages its own gain");
        // Only hero coin lines newer than the anchor accrue (the anchor sits
        // mid-cluster). The alt's line has no anchor row (no bleed into the
        // hero), though it writes its own event row.
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(4282),
            "only coins newer than the anchor accrue"
        );
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry awards"
        );
        // English XP lines emit live events but persist nothing.
        assert_eq!((first.xp_events, first.xp_sum), (45, 4460));
        // The JSON internal-name award for Aberration Anatomy does not resolve
        // against the display-name-only seed, so the English level-up line is
        // the first applicable award and emits a LevelUp outcome.
        assert_eq!(first.levelups, 1);
        assert_eq!((first.prodigy_events, first.prodigy_sum), (6, 4005));
        // Cross-session bleed: the alt session wrote exactly its own gain,
        // and its anchor-less councils line accrued nowhere.
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger rows");
        let alt_qty: HashMap<String, i64> = {
            let conn = pool.get_write().unwrap();
            let mut stmt = conn
                .prepare(
                    "SELECT item_name, SUM(quantity) FROM item_transactions
                     WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                     GROUP BY item_name",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            alt_qty,
            HashMap::from([("Mandrake Root".to_string(), 5)]),
            "alt survivor item/qty"
        );
        assert_eq!(
            currency_delta(&pool, ALT.0, ALT.1),
            None,
            "alt has no wallet row"
        );

        // Provenance: every hero survivor is an English row carrying its JSON
        // claim. A single-side line-id loss shows up as a JSON substitute row
        // or as unclaimed survivors, both invisible to the aggregate tallies.
        {
            let conn = pool.get_write().unwrap();
            let (json_marked, claimed, null_ids): (i64, i64, i64) = conn
                .query_row(
                    "SELECT COALESCE(SUM(json_extract(source_details, '$.json_twin')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(source_line_id IS NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(
                json_marked, 0,
                "no JSON receipt inserted as a substitute row"
            );
            assert_eq!(claimed, 57, "every hero survivor carries its JSON claim");
            assert_eq!(null_ids, 0, "every hero survivor carries a line id");
            let (alt_rows, alt_claimed): (i64, i64) = conn
                .query_row(
                    "SELECT COUNT(*),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'OtherAlt'
                       AND server_name = 'OtherAltServer'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((alt_rows, alt_claimed), (1, 0), "alt survivor is unclaimed");
        }
        // Exact pairing (TODO 214): tallies above cannot see a swap
        // between same-key receipts; the (english, claimed_by) set can.
        assert_claimed_pairs(&pool);

        // Hero council ledger after pass 1: 20 coin receipts (kind
        // `coins_looted`). Pass 2 below asserts this count is unchanged —
        // the seen-guard must stop duplicate ledger rows even though the
        // wallet accumulator re-accrues.
        let hero_councils_pass1 = council_rows(&pool, HERO.0, HERO.1);
        assert_eq!(hero_councils_pass1, 20, "hero council ledger after pass 1");
        assert_quest_completions(&pool);

        // Pass 2: live-mode replay over the same lines converges - nothing
        // new. Scan mode below could retention-skip old entity-less receipts
        // and mask the replay guard, so replay is pinned in live mode.
        // Currency counts in this pass too (`count_currency=true`), so the
        // wallet assert observes the accrual path on replay instead of
        // passing vacuously with counting off: the council ledger's
        // already-seen guard stops duplicate rows, but the accumulator has
        // no per-line memory and re-accrues post-anchor amounts — the
        // documented double-accrue limit pinned in the dispatch council
        // tests (live dispatch assumes fresh lines; the coordinator never
        // re-dispatches a line live, and scan/backfill paths count with
        // the flag off). The expected delta is therefore exactly twice the
        // pass-1 accrual, not stability.
        let second = dispatch_pass(&pool, &gd, &lines, false, true);
        assert_eq!(second.staged_pushes, 0, "replay stages nothing");
        assert_eq!(second.alt_staged, 0, "replay stages nothing for alt");
        assert_eq!(ledger_qty(&pool), expected, "tallies stable");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(8564),
            "wallet re-accrues on synthetic live replay (documented limit)"
        );
        assert_eq!(
            council_rows(&pool, HERO.0, HERO.1),
            hero_councils_pass1,
            "hero council ledger converges on replay (no duplicate rows)"
        );
        assert_quest_completions(&pool);
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry stable"
        );
        assert_eq!(
            skill_level_xp(&pool, "Aberration Anatomy"),
            (39, 60),
            "Aberration Anatomy stable"
        );
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger stable");
        // The alt councils line has no wallet anchor, but it is a real event
        // write: the currency delta no-op is not a zero-write claim.
        let alt_councils: i64 = pool
            .get_write()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM council_events
                 WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                   AND delta = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alt_councils, 1, "alt councils line writes its event row");
        // Scan pass: no new hero writes on the converged DB. Scan mode may
        // retention-skip old entity-less receipts (entity-bearing ones still
        // reach the JSON replay check), so this pins no new hero staging, not
        // replay (the scan assertion checks staged pushes only).
        let scan = dispatch_pass(&pool, &gd, &lines, true, false);
        assert_eq!(scan.staged_pushes, 0, "scan stages nothing");
        // The old alt row is retention-skipped in scan mode; live pass 2 owns
        // alt replay. This only pins no alt staging on the scan path.
        assert_eq!(scan.alt_staged, 0, "scan stages nothing for alt");
        assert_quest_completions(&pool);

        drop(pool);
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut victim = path.as_os_str().to_owned();
            victim.push(suffix);
            let _ = std::fs::remove_file(victim);
        }
    }

    /// Out-of-order sub-pass (TODO 198): the same recorded session with
    /// arrival reversed for loot twins — every `[JSON:AddItem]` line
    /// dispatches before its English twin, whose physical offset is still
    /// lower. This reaches the arms the English-first fixture cannot: the
    /// English consume branch (pending JSON rows consumed in place),
    /// `pair_twins` with multiple same-key candidates pending at once
    /// (same-second Grass x53/x1 picks queued together), and on replay the
    /// JSON own-`source_line_id` arm (a JSON line whose row was
    /// canonicalized by its English twin still hits via its `claimed_by`
    /// trace). End state must equal the English-first ground truth on
    /// every tally asserted below (ledger rows, per-item quantities,
    /// entity attribution, canonical survivor shape, exact claimed pairs,
    /// wallet, skills, XP/prodigy/level-up, alt-session parity): the
    /// consume UPDATE rewrites the JSON-inserted row to the canonical
    /// English shape. Exact `(english, claimed_by)` pairs are asserted
    /// so a same-key pairing swap cannot hide behind green tallies
    /// (TODO 214); within-type arrival order still coincides with offset
    /// order here — `session_scale_replay_converges_json_first_shuffled`
    /// below reverses it (TODO 254) — and `pair_twins` adjacency itself
    /// is pinned by `chat_twin` unit tests.
    #[test]
    fn session_scale_replay_converges_json_first() {
        let (pool, path) = test_pool();
        let gd = game_data();
        seed_skill(&gd, "Carpentry", 16);
        seed_skill(&gd, "Aberration Anatomy", 39);
        // Same UTC anchor instant as the English-first guard (local
        // 16:20:42 at -05:00); duplicated here so this guard stands alone.
        pool.get_write()
            .unwrap()
            .execute(
                "INSERT INTO currency_estimate
                    (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
                 VALUES ('GuardHero','Dreva','GOLD',1000,'2026-12-20 21:20:42',0)",
                [],
            )
            .unwrap();

        let lines = json_first_order(&parse_fixture());
        let first = dispatch_pass(&pool, &gd, &lines, false, true);

        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger rows");
        assert_eq!(
            ledger_qty(&pool),
            expected_hero_qty(),
            "hero per-item tallies"
        );
        assert_eq!(first.staged_pushes, 57, "exactly-once staging (JSON side)");
        assert_eq!(first.staged_qty, 346, "staged quantity matches ledger");
        assert_eq!(first.alt_staged, 1, "alt session stages its own gain");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(4282),
            "only coins newer than the anchor accrue"
        );
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry awards"
        );
        // Parity (TODO 213): XP/level-up/prodigy outcomes and the alt
        // session's quantity/wallet equal the English-first ground truth
        // (non-loot lines keep relative order under the partition).
        assert_eq!((first.xp_events, first.xp_sum), (45, 4460));
        assert_eq!(first.levelups, 1);
        assert_eq!((first.prodigy_events, first.prodigy_sum), (6, 4005));
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger rows");
        let alt_qty: HashMap<String, i64> = {
            let conn = pool.get_write().unwrap();
            let mut stmt = conn
                .prepare(
                    "SELECT item_name, SUM(quantity) FROM item_transactions
                     WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                     GROUP BY item_name",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            alt_qty,
            HashMap::from([("Mandrake Root".to_string(), 5)]),
            "alt survivor item/qty"
        );
        assert_eq!(
            currency_delta(&pool, ALT.0, ALT.1),
            None,
            "alt has no wallet row"
        );
        // Canonical survivor shape after consume: every hero row is the
        // English-shaped row carrying both line ids, exactly as in the
        // English-first order — no pending JSON rows survive, none is
        // left unclaimed, and no line identity was lost in the rewrite.
        {
            let conn = pool.get_write().unwrap();
            let (json_marked, claimed, null_ids): (i64, i64, i64) = conn
                .query_row(
                    "SELECT COALESCE(SUM(json_extract(source_details, '$.json_twin')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(source_line_id IS NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(json_marked, 0, "no pending JSON receipt left unconsumed");
            assert_eq!(claimed, 57, "every hero survivor carries its JSON claim");
            assert_eq!(null_ids, 0, "every hero survivor carries a line id");
            // Alt parity (TODO 213): quantity/provenance equal ground truth.
            let (alt_rows, alt_claimed): (i64, i64) = conn
                .query_row(
                    "SELECT COUNT(*),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'OtherAlt'
                       AND server_name = 'OtherAltServer'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((alt_rows, alt_claimed), (1, 0), "alt survivor is unclaimed");
        }
        // Exact pairing (TODO 214): a consume-side swap between same-key
        // receipts changes this set while tallies stay green.
        assert_claimed_pairs(&pool);
        // Entity attribution survives the consume rewrite exactly as the
        // English-first claim stamp leaves it.
        assert_entity_twins(&pool);
        let hero_councils_pass1 = council_rows(&pool, HERO.0, HERO.1);
        assert_eq!(hero_councils_pass1, 20, "hero council ledger after pass 1");
        assert_quest_completions(&pool);

        // Replay in the same JSON-first order converges: JSON lines hit
        // their own canonicalized rows via the `claimed_by` trace, English
        // lines hit via `source_line_id`, and nothing stages or doubles.
        // Currency counts (as in the English-first pass 2), so the wallet
        // re-accrues to exactly twice the pass-1 delta (documented limit).
        let second = dispatch_pass(&pool, &gd, &lines, false, true);
        assert_eq!(second.staged_pushes, 0, "replay stages nothing");
        assert_eq!(second.alt_staged, 0, "replay stages nothing for alt");
        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger stable");
        assert_eq!(ledger_qty(&pool), expected_hero_qty(), "tallies stable");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(8564),
            "wallet re-accrues on synthetic live replay (documented limit)"
        );
        assert_eq!(
            council_rows(&pool, HERO.0, HERO.1),
            hero_councils_pass1,
            "hero council ledger converges on replay (no duplicate rows)"
        );
        assert_quest_completions(&pool);
        // Post-replay skill stability + alt council row (TODO 213 parity).
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry stable"
        );
        assert_eq!(
            skill_level_xp(&pool, "Aberration Anatomy"),
            (39, 60),
            "Aberration Anatomy stable"
        );
        let alt_councils: i64 = pool
            .get_write()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM council_events
                 WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                   AND delta = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alt_councils, 1, "alt councils line writes its event row");
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger stable");

        drop(pool);
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut victim = path.as_os_str().to_owned();
            victim.push(suffix);
            let _ = std::fs::remove_file(victim);
        }
    }

    /// Shuffled-arrival sub-pass (TODO 254): JSON-first arrival with the
    /// JSON side reversed (see `json_first_shuffled_order`), so pending
    /// JSON rows insert in descending offset order while English lines
    /// arrive ascending — arrival-FIFO and offset-FIFO desync. End state
    /// must equal the same ground truth as both guards above — ledger
    /// rows, per-item quantities, exact claimed pairs, provenance
    /// shape, wallet, skills, alt parity — proving the CONSUME arm pairs
    /// by offset adjacency, not arrival FIFO. (The claim arm's mirror
    /// coincidence and adjacency-less offset-FIFO consume are pinned by
    /// `session_scale_replay_converges_english_first_shuffled` and
    /// `session_scale_replay_converges_json_first_dropped_twin` below,
    /// TODO 255.)
    /// Replay converges the same way. Under a first-pending-rowid
    /// consume mutant the unshuffled JSON-first guard stays green while
    /// this one goes red on the exact claimed pairs.
    #[test]
    fn session_scale_replay_converges_json_first_shuffled() {
        let (pool, path) = test_pool();
        let gd = game_data();
        seed_skill(&gd, "Carpentry", 16);
        seed_skill(&gd, "Aberration Anatomy", 39);
        pool.get_write()
            .unwrap()
            .execute(
                "INSERT INTO currency_estimate
                    (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
                 VALUES ('GuardHero','Dreva','GOLD',1000,'2026-12-20 21:20:42',0)",
                [],
            )
            .unwrap();

        let lines = json_first_shuffled_order(&parse_fixture());
        let first = dispatch_pass(&pool, &gd, &lines, false, true);

        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger rows");
        assert_eq!(
            ledger_qty(&pool),
            expected_hero_qty(),
            "hero per-item tallies"
        );
        assert_eq!(first.staged_pushes, 57, "exactly-once staging (JSON side)");
        assert_eq!(first.staged_qty, 346, "staged quantity matches ledger");
        assert_eq!(first.alt_staged, 1, "alt session stages its own gain");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(4282),
            "only coins newer than the anchor accrue"
        );
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry awards"
        );
        assert_eq!((first.xp_events, first.xp_sum), (45, 4460));
        assert_eq!(first.levelups, 1);
        assert_eq!((first.prodigy_events, first.prodigy_sum), (6, 4005));
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger rows");
        let alt_qty: HashMap<String, i64> = {
            let conn = pool.get_write().unwrap();
            let mut stmt = conn
                .prepare(
                    "SELECT item_name, SUM(quantity) FROM item_transactions
                     WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                     GROUP BY item_name",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(
            alt_qty,
            HashMap::from([("Mandrake Root".to_string(), 5)]),
            "alt survivor item/qty"
        );
        assert_eq!(
            currency_delta(&pool, ALT.0, ALT.1),
            None,
            "alt has no wallet row"
        );
        {
            let conn = pool.get_write().unwrap();
            let (json_marked, claimed, null_ids): (i64, i64, i64) = conn
                .query_row(
                    "SELECT COALESCE(SUM(json_extract(source_details, '$.json_twin')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(source_line_id IS NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(json_marked, 0, "no pending JSON receipt left unconsumed");
            assert_eq!(claimed, 57, "every hero survivor carries its JSON claim");
            assert_eq!(null_ids, 0, "every hero survivor carries a line id");
            let (alt_rows, alt_claimed): (i64, i64) = conn
                .query_row(
                    "SELECT COUNT(*),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'OtherAlt'
                       AND server_name = 'OtherAltServer'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((alt_rows, alt_claimed), (1, 0), "alt survivor is unclaimed");
        }
        // The swap-sensitive assert: under reversed arrival, an
        // arrival-FIFO pairing picks the wrong same-key candidate and
        // this set diverges while every tally above stays green.
        assert_claimed_pairs(&pool);
        assert_entity_twins(&pool);
        let hero_councils_pass1 = council_rows(&pool, HERO.0, HERO.1);
        assert_eq!(hero_councils_pass1, 20, "hero council ledger after pass 1");
        assert_quest_completions(&pool);

        let second = dispatch_pass(&pool, &gd, &lines, false, true);
        assert_eq!(second.staged_pushes, 0, "replay stages nothing");
        assert_eq!(second.alt_staged, 0, "replay stages nothing for alt");
        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger stable");
        assert_eq!(ledger_qty(&pool), expected_hero_qty(), "tallies stable");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(8564),
            "wallet re-accrues on synthetic live replay (documented limit)"
        );
        assert_eq!(
            council_rows(&pool, HERO.0, HERO.1),
            hero_councils_pass1,
            "hero council ledger converges on replay (no duplicate rows)"
        );
        assert_quest_completions(&pool);
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry stable"
        );
        assert_eq!(
            skill_level_xp(&pool, "Aberration Anatomy"),
            (39, 60),
            "Aberration Anatomy stable"
        );
        let alt_councils: i64 = pool
            .get_write()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM council_events
                 WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                   AND delta = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alt_councils, 1, "alt councils line writes its event row");
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger stable");
        // Pairing stays exact after the shuffled replay, not just pass 1.
        assert_claimed_pairs(&pool);

        drop(pool);
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut victim = path.as_os_str().to_owned();
            victim.push(suffix);
            let _ = std::fs::remove_file(victim);
        }
    }

    /// English-first shuffled sub-pass (TODO 255): all English rows insert
    /// first, then the `[JSON:AddItem]` side arrives reversed (see
    /// `english_first_shuffled_order`), so the CLAIM arm must pair each
    /// JSON receipt with its offset-adjacent English twin among every
    /// same-key candidate already present — a first-rowid claim selection
    /// passes the physical English-first guard (only the true twin is
    /// unclaimed when each JSON arrives there) but diverges here, while
    /// tallies stay green. End state equals the same ground truth as the
    /// guards above, including exact claimed pairs, after pass 1 and
    /// after a same-order replay. Under a first-rowid claim mutant this
    /// guard goes red on the exact claimed pairs while
    /// `session_scale_chat_replay_converges` stays green.
    #[test]
    fn session_scale_replay_converges_english_first_shuffled() {
        let (pool, path) = test_pool();
        let gd = game_data();
        seed_skill(&gd, "Carpentry", 16);
        seed_skill(&gd, "Aberration Anatomy", 39);
        pool.get_write()
            .unwrap()
            .execute(
                "INSERT INTO currency_estimate
                    (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
                 VALUES ('GuardHero','Dreva','GOLD',1000,'2026-12-20 21:20:42',0)",
                [],
            )
            .unwrap();

        let lines = english_first_shuffled_order(&parse_fixture());
        let first = dispatch_pass(&pool, &gd, &lines, false, true);

        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger rows");
        assert_eq!(
            ledger_qty(&pool),
            expected_hero_qty(),
            "hero per-item tallies"
        );
        assert_eq!(
            first.staged_pushes, 57,
            "exactly-once staging (English side)"
        );
        assert_eq!(first.staged_qty, 346, "staged quantity matches ledger");
        assert_eq!(first.alt_staged, 1, "alt session stages its own gain");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(4282),
            "only coins newer than the anchor accrue"
        );
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry awards"
        );
        assert_eq!((first.xp_events, first.xp_sum), (45, 4460));
        assert_eq!(first.levelups, 1);
        assert_eq!((first.prodigy_events, first.prodigy_sum), (6, 4005));
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger rows");
        {
            let conn = pool.get_write().unwrap();
            let (json_marked, claimed, null_ids): (i64, i64, i64) = conn
                .query_row(
                    "SELECT COALESCE(SUM(json_extract(source_details, '$.json_twin')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(source_line_id IS NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(
                json_marked, 0,
                "no JSON receipt inserted as a substitute row"
            );
            assert_eq!(claimed, 57, "every hero survivor carries its JSON claim");
            assert_eq!(null_ids, 0, "every hero survivor carries a line id");
            let (alt_rows, alt_claimed): (i64, i64) = conn
                .query_row(
                    "SELECT COUNT(*),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'OtherAlt'
                       AND server_name = 'OtherAltServer'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((alt_rows, alt_claimed), (1, 0), "alt survivor is unclaimed");
        }
        // The swap-sensitive assert: under reversed JSON arrival, a
        // first-rowid claim picks the wrong same-key candidate and this
        // set diverges while every tally above stays green.
        assert_claimed_pairs(&pool);
        assert_entity_twins(&pool);
        let hero_councils_pass1 = council_rows(&pool, HERO.0, HERO.1);
        assert_eq!(hero_councils_pass1, 20, "hero council ledger after pass 1");
        assert_quest_completions(&pool);

        let second = dispatch_pass(&pool, &gd, &lines, false, true);
        assert_eq!(second.staged_pushes, 0, "replay stages nothing");
        assert_eq!(second.alt_staged, 0, "replay stages nothing for alt");
        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger stable");
        assert_eq!(ledger_qty(&pool), expected_hero_qty(), "tallies stable");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(8564),
            "wallet re-accrues on synthetic live replay (documented limit)"
        );
        assert_eq!(
            council_rows(&pool, HERO.0, HERO.1),
            hero_councils_pass1,
            "hero council ledger converges on replay (no duplicate rows)"
        );
        assert_quest_completions(&pool);
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry stable"
        );
        assert_eq!(
            skill_level_xp(&pool, "Aberration Anatomy"),
            (39, 60),
            "Aberration Anatomy stable"
        );
        let alt_councils: i64 = pool
            .get_write()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM council_events
                 WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                   AND delta = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alt_councils, 1, "alt councils line writes its event row");
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger stable");
        assert_claimed_pairs(&pool);

        drop(pool);
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut victim = path.as_os_str().to_owned();
            victim.push(suffix);
            let _ = std::fs::remove_file(victim);
        }
    }

    /// Dropped-twin sub-pass (TODO 255): JSON-first arrival with one
    /// `[JSON:AddItem]` twin removed and the duplicate-pair English lines
    /// swapped (see `json_first_dropped_twin_order`). The dropped pickup's
    /// English line faces only its peer's pending JSON — offset adjacency
    /// (`are_loot_twins`: English after JSON) blocks the consume, so that
    /// survivor stays a single unclaimed row, while the peer English later
    /// consumes its own JSON. An offset-FIFO consume with no adjacency
    /// check takes the peer JSON for the dropped English and goes red on
    /// the exact claimed pairs plus the unclaimed-survivor assert, while
    /// the complete-fixture guards stay green under that mutant. The rest
    /// of the end state equals the standard ground truth (the dropped
    /// English inserts and stages its own gain, so row/quantity totals
    /// are unchanged); exactly one pair — the dropped twin's — is absent.
    #[test]
    fn session_scale_replay_converges_json_first_dropped_twin() {
        let (pool, path) = test_pool();
        let gd = game_data();
        seed_skill(&gd, "Carpentry", 16);
        seed_skill(&gd, "Aberration Anatomy", 39);
        pool.get_write()
            .unwrap()
            .execute(
                "INSERT INTO currency_estimate
                    (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
                 VALUES ('GuardHero','Dreva','GOLD',1000,'2026-12-20 21:20:42',0)",
                [],
            )
            .unwrap();

        let (lines, dropped_english, dropped_json, peer_english, peer_json) =
            json_first_dropped_twin_order(&parse_fixture());
        let first = dispatch_pass(&pool, &gd, &lines, false, true);

        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger rows");
        assert_eq!(
            ledger_qty(&pool),
            expected_hero_qty(),
            "hero per-item tallies"
        );
        assert_eq!(
            first.staged_pushes, 57,
            "exactly-once staging (dropped twin inserts)"
        );
        assert_eq!(first.staged_qty, 346, "staged quantity matches ledger");
        assert_eq!(first.alt_staged, 1, "alt session stages its own gain");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(4282),
            "only coins newer than the anchor accrue"
        );
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry awards"
        );
        assert_eq!((first.xp_events, first.xp_sum), (45, 4460));
        assert_eq!(first.levelups, 1);
        assert_eq!((first.prodigy_events, first.prodigy_sum), (6, 4005));
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger rows");
        {
            let conn = pool.get_write().unwrap();
            let (json_marked, claimed, null_ids): (i64, i64, i64) = conn
                .query_row(
                    "SELECT COALESCE(SUM(json_extract(source_details, '$.json_twin')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(json_extract(source_details, '$.claimed_by')
                                         IS NOT NULL), 0),
                            COALESCE(SUM(source_line_id IS NULL), 0)
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(json_marked, 0, "no pending JSON receipt left unconsumed");
            assert_eq!(
                claimed, 56,
                "every hero survivor except the dropped twin is claimed"
            );
            assert_eq!(null_ids, 0, "every hero survivor carries a line id");
        }
        // The dropped English survivor: exactly one row, no claim marker.
        {
            let conn = pool.get_write().unwrap();
            let (n, claimed_by, json_twin, qty): (i64, Option<String>, Option<String>, i64) = conn
                .query_row(
                    "SELECT COUNT(*),
                            MAX(json_extract(source_details, '$.claimed_by')),
                            MAX(json_extract(source_details, '$.json_twin')),
                            MAX(quantity)
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'
                       AND source_line_id = ?1",
                    rusqlite::params![dropped_english],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .unwrap();
            assert_eq!(n, 1, "dropped-twin English survivor is a single row");
            assert_eq!(claimed_by, None, "adjacency blocks the wrong consume");
            assert_eq!(
                json_twin, None,
                "dropped-twin English row is not a pending JSON row"
            );
            assert_eq!(qty, 53, "dropped-twin English survivor quantity");
            let dropped_claims: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'
                       AND json_extract(source_details, '$.claimed_by') = ?1",
                    rusqlite::params![dropped_json],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(dropped_claims, 0, "dropped JSON line is claimed by nobody");
            let peer_claimed_by: Option<String> = conn
                .query_row(
                    "SELECT json_extract(source_details, '$.claimed_by')
                     FROM item_transactions
                     WHERE character_name = 'GuardHero' AND server_name = 'Dreva'
                       AND source_line_id = ?1",
                    rusqlite::params![peer_english],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                peer_claimed_by.as_deref(),
                Some(peer_json.as_str()),
                "peer English still consumes its own JSON"
            );
        }
        // Exact pairs minus the dropped twin: under an adjacency-less
        // offset-FIFO consume the dropped English takes the peer pair and
        // this set diverges while tallies stay green.
        assert_claimed_pairs_excluding(&pool, Some(&dropped_json));
        assert_entity_twins(&pool);
        let hero_councils_pass1 = council_rows(&pool, HERO.0, HERO.1);
        assert_eq!(hero_councils_pass1, 20, "hero council ledger after pass 1");
        assert_quest_completions(&pool);

        let second = dispatch_pass(&pool, &gd, &lines, false, true);
        assert_eq!(second.staged_pushes, 0, "replay stages nothing");
        assert_eq!(second.alt_staged, 0, "replay stages nothing for alt");
        assert_eq!(ledger_rows(&pool, HERO.0, HERO.1), 57, "hero ledger stable");
        assert_eq!(ledger_qty(&pool), expected_hero_qty(), "tallies stable");
        assert_eq!(
            currency_delta(&pool, HERO.0, HERO.1),
            Some(8564),
            "wallet re-accrues on synthetic live replay (documented limit)"
        );
        assert_eq!(
            council_rows(&pool, HERO.0, HERO.1),
            hero_councils_pass1,
            "hero council ledger converges on replay (no duplicate rows)"
        );
        assert_quest_completions(&pool);
        assert_eq!(
            skill_level_xp(&pool, "Carpentry"),
            (57, 500),
            "Carpentry stable"
        );
        assert_eq!(
            skill_level_xp(&pool, "Aberration Anatomy"),
            (39, 60),
            "Aberration Anatomy stable"
        );
        let alt_councils: i64 = pool
            .get_write()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM council_events
                 WHERE character_name = 'OtherAlt' AND server_name = 'OtherAltServer'
                   AND delta = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alt_councils, 1, "alt councils line writes its event row");
        assert_eq!(ledger_rows(&pool, ALT.0, ALT.1), 1, "alt ledger stable");
        assert_claimed_pairs_excluding(&pool, Some(&dropped_json));

        drop(pool);
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut victim = path.as_os_str().to_owned();
            victim.push(suffix);
            let _ = std::fs::remove_file(victim);
        }
    }
}
