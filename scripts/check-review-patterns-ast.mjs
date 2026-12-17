// TypeScript-AST silence gate used by scripts/check-review-patterns.py.
//
// Covers two user-facing silent-failure shapes that text regexes handled
// poorly:
//   1. a promise `.catch(...)` handler whose body only logs (or resets a
//      cache/promise variable) — e.g. `invoke("x").catch((e) => console.error(e))`;
//   2. a `try { ... } catch (...) { ... }` block whose catch body only logs
//      or is empty.
//
// The receiver exemptions for promise catches (banner methods, best-effort
// resolveItem enrichment, fire-and-forget log_startup) are unchanged from the
// regex gate, but evaluated on the AST so a generic function-type containing
// `>` followed by `(` can no longer masquerade as the invoked command.
//
// Pre-existing catch handlers are grandfathered through ALLOWLIST below. The
// allowlist keys are line-independent (file + kind + enclosing function +
// catch signature) and count-bounded: moving/formatting code keeps an entry
// valid, but a new catch in the same function with the same log message
// increases the count and still fires. Categories document why each shape is
// accepted; adding an entry is a deliberate review decision, never a wildcard
// exemption.
//
// Protocol: JSON lines on stdin/stdout, one {"label", "text"} request per line
// and one {"findings": [...]} or {"error": "..."} response per line. The
// helper is launched once per Python gate run (see check-review-patterns.py)
// so tree scans and self-test fixtures reuse a single Node process.
//
// Exit contract: a missing/broken TypeScript module or malformed request is
// reported to the caller, which fails closed.

import path from "node:path";
import readline from "node:readline";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const require = createRequire(path.join(repoRoot, "package.json"));
const ts = require("typescript");
const { parse: parseSfc } = require("@vue/compiler-sfc");

// Curated allowlist of pre-existing graceful-degradation catches. Keys are
// `<file path>::<promise|try>::<enclosing function>::<catch signature>`, where
// the signature is the console message(s) logged by the catch (or `empty` /
// `cache-reset:<name>`). Values are per-file occurrence counts.
const ALLOWLIST_BY_CATEGORY = {
  // Build-planner preset/derived-data fallbacks: ability/power/item
  // lookups, icon previews, derived caches and best-effort gear remember keep
  // the previous/default preset UI instead of blocking it. The promise entries
  // are preset-list reloads whose last good list stays rendered.
  "preset-fallback": {
    "src/components/Character/BuildPlanner/AbilityBarEditor.vue::try::loadAbilities::empty": 2,
    "src/components/Character/BuildPlanner/AbilityBarSummary.vue::try::resolveAbilityIcons::empty": 1,
    "src/components/Character/BuildPlanner/AbilityPickerDialog.vue::try::loadAbilities::empty": 3,
    "src/components/Character/BuildPlanner/BuildPlannerScreen.vue::promise::onMounted()::[buildPlanner] Initial load failed:": 1,
    "src/components/Character/BuildPlanner/BuildPlannerScreen.vue::promise::watch()::[buildPlanner] Reload for character failed:": 1,
    "src/components/Character/BuildPlanner/ItemPickerDialog.vue::try::onPreview::empty": 1,
    "src/components/Character/BuildPlanner/ModAssignment.vue::try::resolveEffects::empty": 1,
    "src/components/Character/BuildPlanner/ModSlotBar.vue::try::resolveEffects::empty": 1,
    "src/composables/useBuildCrossRef.ts::try::refreshCrossRef::cache-reset:tsysAbilityCache": 1,
    "src/composables/useBuildModEffects.ts::try::resolve::empty": 2,
    "src/composables/useBuildStats.ts::try::refreshItemAttributes::empty": 1,
    "src/stores/buildPlannerStore.ts::try::applyEquippedGear::[buildPlanner] Could not save gear choices:": 1,
    "src/stores/buildPlannerStore.ts::try::loadPowerSkillsForMods::[buildPlanner] Could not resolve mod skills:": 1,
    "src/stores/buildPlannerStore.ts::try::resolveSlotItemData::empty": 1,
  },
  // Icon/tooltip/inline-reference fetches where the designed fallback is a
  // placeholder, raw reference, or hidden icon — display enrichment only.
  "decorative-icon": {
    "src/components/Character/InventoryItemPanel.vue::try::loadItem::empty": 1,
    "src/components/Character/InventoryLargeGrid.vue::try::loadItem::empty": 1,
    "src/components/Character/InventorySmallGrid.vue::try::loadItem::empty": 1,
    "src/components/Character/ModPowerInline.vue::try::loadData::Failed to load TSys power: ${...}": 1,
    "src/components/Dashboard/widgets/GiftWatcherWidget.vue::try::resolveInventoryItems::GiftWatcher: failed to resolve items": 1,
    "src/components/DataBrowser/AbilityBrowser.vue::try::selectFamily::Icon fetch failed:": 1,
    "src/components/DataBrowser/EffectBrowser.vue::try::selectEffect::Icon fetch failed:": 1,
    "src/components/DataBrowser/ItemSearch.vue::try::selectItem::Icon fetch failed:": 1,
    "src/components/DataBrowser/SkillBrowser.vue::try::selectSkill::Icon fetch failed:": 1,
    "src/components/Gourmand/FoodItemWithTooltip.vue::try::loadData::Failed to load item: ${...}": 1,
    "src/components/Shared/Ability/AbilityInline.vue::try::loadData::Failed to resolve ability: ${...}": 1,
    "src/components/Shared/Ability/AbilityInline.vue::try::loadIcon::Icon load failed for ability: ${...}": 1,
    "src/components/Shared/Item/ItemIconOnly.vue::try::loadData::Failed to load item: ${...}": 1,
    "src/components/Shared/Item/ItemIconPlus.vue::try::loadData::Failed to load item: ${...}": 1,
    "src/components/Shared/Item/ItemInline.vue::try::loadData::Failed to resolve item: ${...}": 1,
    "src/components/Shared/Item/ItemMinicard.vue::try::loadData::Failed to resolve item: ${...}": 1,
    "src/components/Shared/ItemCard.vue::try::loadItemData::Failed to load item: ${...}": 1,
    "src/components/Shared/Quest/QuestInline.vue::try::loadData::Failed to resolve quest: ${...}": 1,
    "src/components/Shared/Recipe/RecipeInline.vue::try::loadData::Failed to resolve recipe: ${...}": 1,
    "src/components/Shared/ReferenceShelf/ShelfChip.vue::try::loadTooltipData::Failed to load tooltip data for ${...}": 1,
    "src/components/Shared/Skill/SkillInline.vue::try::loadData::Failed to resolve skill: ${...}": 1,
  },
  // Secondary/auxiliary data loads (stats, almanacs, history, browser
  // lookups, domain refreshes) that leave the last-known or empty view on
  // failure; no user data is mutated.
  "enrichment-load": {
    "src/components/Character/ComputedStatsCard.vue::try::refresh::Failed to compute stats:": 1,
    "src/components/Character/InventoryView.vue::try::loadVaultZones::Failed to load vault zones:": 1,
    "src/components/Character/PlayerAttributesCard.vue::try::loadAttributes::Failed to load attribute extremes:": 1,
    "src/components/Character/ReportStatsSection.vue::try::loadPoopingStats::Failed to load pooping stats:": 1,
    "src/components/Character/ReportStatsSection.vue::try::loadStats::Failed to load report stats:": 1,
    "src/components/Character/SkillDetailPanel.vue::try::watch()::Failed to load skill detail:": 1,
    "src/components/Character/SkillsScreen.vue::try::loadCdnSkills::Failed to load CDN skills:": 1,
    "src/components/Chat/ChannelView.vue::try::loadChannels::Failed to load channels:": 1,
    "src/components/Chat/PoemsView.vue::try::loadPoems::[poems] Failed to load poems:": 1,
    "src/components/Chat/TellsView.vue::try::loadConversations::Failed to load conversations:": 1,
    "src/components/Crafting/DynamicIngredientPicker.vue::try::onMounted()::[crafting] Failed to load keyword items:": 1,
    "src/components/Crafting/DynamicItemsTab.vue::try::onMounted()::[crafting] Failed to load ingredient keywords:": 1,
    "src/components/Crafting/HistoryTab.vue::try::refresh::[crafting] Failed to load history:": 1,
    "src/components/Crafting/LevelingTab.vue::try::reloadLevelForIdentity::[crafting] Failed to reload leveling state:": 1,
    "src/components/Crafting/ProjectEntryCard.vue::try::watch()::[crafting] Failed to resolve entry ingredients:": 1,
    "src/components/Crafting/ProjectsTab.vue::try::checkProjectAvailability::[crafting] Availability check failed:": 1,
    "src/components/Crafting/ProjectsTab.vue::try::resolveGroup::[crafting] Group resolve failed:": 1,
    "src/components/Crafting/ProjectsTab.vue::try::resolveProject::[crafting] Failed to resolve project entry \"${...}": 1,
    "src/components/Crafting/QuickCalcTab.vue::try::checkAvailability::[crafting] Availability check failed:": 1,
    "src/components/Crafting/QuickCalcTab.vue::try::resolve::[crafting] Resolve failed:": 1,
    "src/components/Crafting/RecipeBookTab.vue::try::loadCraftingSkills::[recipe-book] Failed to load crafting skills:": 1,
    "src/components/Crafting/SkillsTab.vue::try::computeMaterialSummary::[crafting-skills] Failed to compute material summary:": 1,
    "src/components/Crafting/SkillsTab.vue::try::loadSkills::[crafting-skills] Failed to load skills:": 1,
    "src/components/Dashboard/widgets/GardenAlmanacWidget.vue::try::loadAlmanac::Failed to load garden almanac:": 1,
    "src/components/Dashboard/widgets/HarvestAlmanacWidget.vue::try::loadAlmanac::Failed to load harvest almanac:": 1,
    "src/components/Dashboard/widgets/HoplologyWidget.vue::try::loadData::Failed to load hoplology data:": 1,
    "src/components/Dashboard/widgets/HoplologyWidget.vue::try::loadToStudyItems::Failed to load to-study items:": 1,
    "src/components/Dashboard/widgets/MessagesWidget.vue::try::loadMessages::[messages-widget] Failed to load messages:": 1,
    "src/components/Dashboard/widgets/MilkingTimersWidget.vue::try::loadLeaderboards::Failed to load milking leaderboards:": 1,
    "src/components/Dashboard/widgets/WordsOfPowerWidget.vue::try::loadWords::Failed to load words of power:": 1,
    "src/components/DataBrowser/ItemSearch.vue::try::onMounted()::Failed to load filter data:": 1,
    "src/components/DataBrowser/ItemSearch.vue::try::openProject::Failed to load project:": 1,
    "src/components/Farming/DatabaseTab.vue::try::loadCombatSkills::[database-tab] Failed to load combat skills:": 1,
    "src/components/Farming/DatabaseTab.vue::try::loadDatabase::[database-tab] Failed to load database:": 1,
    "src/components/Farming/DatabaseTab.vue::try::loadImportedSources::[database-tab] Failed to load imported sources:": 1,
    "src/components/Settings/ChatLogsSettings.vue::try::loadChatStats::Failed to load chat stats:": 1,
    "src/components/Settings/UserDataSettings.vue::try::loadStats::Failed to load database stats:": 1,
    "src/components/StallTracker/StallInventoryTab.vue::try::loadBaselines::[StallInventoryTab] loadBaselines failed:": 1,
    "src/composables/useChatDateNav.ts::try::loadDays::Failed to load chat days:": 1,
    "src/composables/useMoonPhase.ts::try::refresh::[useMoonPhase] Failed to get moon phase:": 1,
    "src/composables/useStatehelmTracker.ts::try::loadGiftLog::Failed to load gift log:": 1,
    "src/stores/breweryStore.ts::try::fetchAllPowerInfo::Failed to fetch TSys power info batch:": 1,
    "src/stores/breweryStore.ts::try::loadDiscoveries::Failed to load brewing discoveries:": 1,
    "src/stores/combatStore.ts::try::loadHistoricBaseline::[combat] Failed to load historic baseline:": 1,
    "src/stores/craftingStore.ts::try::buildProjectNeedsIndex::[crafting] Needs index: failed to resolve project \"${...}": 1,
    "src/stores/craftingStore.ts::try::checkMaterialAvailability::[crafting] Failed to check storage availability:": 1,
    "src/stores/craftingStore.ts::try::queryItemStock::[crafting] Failed to query item stock:": 1,
    "src/stores/craftingStore.ts::try::resolveStockTargets::[crafting] Failed to check stock targets:": 1,
    "src/stores/deathStore.ts::try::loadDeaths::[deaths] Failed to load deaths:": 1,
    "src/stores/farmingStore.ts::try::loadBossBaseline::[farming] Failed to load boss baseline:": 1,
    "src/stores/gameStateStore.ts::try::fetchArenaStats::[gameStateStore] Failed to load arena stats:": 1,
    "src/stores/gameStateStore.ts::try::fetchArenaTips::[gameStateStore] Failed to load arena tips:": 1,
    "src/stores/gameStateStore.ts::try::fetchBloodTarget::[gameStateStore] Failed to load blood target:": 1,
    "src/stores/gameStateStore.ts::try::fetchCombatWisdomMonsters::[gameStateStore] Failed to load combat wisdom monsters:": 1,
    "src/stores/gameStateStore.ts::try::fetchCurrencyEstimate::[gameStateStore] Failed to load currency estimate:": 1,
    "src/stores/gameStateStore.ts::try::fetchRouletteStats::[gameStateStore] Failed to load roulette stats:": 1,
    "src/stores/gameStateStore.ts::try::fetchWardenReport::[gameStateStore] Failed to load warden report:": 1,
    "src/stores/gameStateStore.ts::try::loadCombatSkillNames::[gameStateStore] Failed to load combat skills:": 1,
    "src/stores/gameStateStore.ts::try::loadStorageVaults::[gameStateStore] Failed to load storage vault metadata:": 1,
    "src/stores/gameStateStore.ts::try::loadTrackedSkills::[gameStateStore] Failed to load tracked skills:": 1,
    "src/stores/gameStateStore.ts::try::refreshDomain::[gameStateStore] Failed to refresh ${...}": 1,
    "src/stores/resuscitateStore.ts::try::loadResuscitations::[resuscitations] Failed to load:": 1,
    "src/stores/settingsStore.ts::try::initialize::Failed to get settings file path:": 1,
    "src/stores/stallTrackerStore.ts::try::loadFilterOptions::[stallTrackerStore] Failed to load filter options:": 1,
    "src/stores/stallTrackerStore.ts::try::loadStats::[stallTrackerStore] Failed to load stats:": 1,
    "src/stores/surveyTrackerStore.ts::try::refreshAnalytics::[surveyTracker] analytics refresh failed:": 1,
    "src/stores/surveyTrackerStore.ts::try::refreshHistorical::[surveyTracker] historical refresh failed:": 1,
    "src/stores/surveyTrackerStore.ts::try::refreshRecentSessions::[surveyTracker] recent sessions refresh failed:": 1,
    "src/stores/surveyTrackerStore.ts::try::refreshStatus::[surveyTracker] status refresh failed:": 1,
  },
  // Background pollers, watchers, startup backfill/listener/auto-watch
  // diagnostics, auto-imports, cache/CDN/update checks and notification beeps:
  // retried or re-run later, never a user-facing action.
  "background-poll": {
    "src/composables/useAutoSkillbookWatch.ts::try::refreshEphemeral::[auto-watch] Failed to read session set:": 1,
    "src/stores/breweryStore.ts::try::onInventoryImported::Brewery auto-scan failed:": 1,
    "src/stores/characterStore.ts::try::initForActiveCharacterBody::Auto-import latest report:": 1,
    "src/stores/characterStore.ts::try::initInventoryForActiveCharacterBody::Auto-import inventory:": 1,
    "src/stores/characterStore.ts::try::loadAllCharacterItems::Cross-character inventory backfill:": 1,
    "src/stores/characterStore.ts::try::pollForNewReportsBody::Inventory watch poll error:": 1,
    "src/stores/characterStore.ts::try::pollForNewReportsBody::Report watch poll error:": 1,
    "src/stores/cooksHelperStore.ts::try::tryAutoImport::Cook's Helper auto-import:": 1,
    "src/stores/coordinatorStore.ts::try::refreshStatus::Failed to get coordinator status:": 1,
    "src/stores/coordinatorStore.ts::try::stopPolling::Failed to stop background polling:": 1,
    "src/stores/gameDataStore.ts::try::checkCdnVersion::empty": 1,
    "src/stores/gameDataStore.ts::try::refreshCacheStatus::get_cache_status failed:": 1,
    "src/stores/gourmandStore.ts::try::tryAutoImport::Gourmand auto-import:": 1,
    "src/stores/startupStore.ts::promise::runStartupTasksBody::log_startup": 1,
    "src/stores/startupStore.ts::promise::startBackfills::Startup backfills failed to start: | log_startup": 1,
    "src/stores/startupStore.ts::try::initialize::Failed to register startup listeners: | log_startup": 1,
    "src/stores/updateStore.ts::try::checkForUpdate::empty": 1,
    "src/stores/watchwordAlertStore.ts::try::playNotificationBeep::[watchword-alert] Failed to play notification beep:": 1,
  },
  // Empty catches for intentional parse/lookup/config/clipboard fallbacks
  // (the comment in each block states the degradation).
  "lookup-fallback": {
    "src/components/Character/SkillDetailPanel.vue::try::map()::empty": 1,
    "src/components/Crafting/ProjectsTab.vue::try::onMounted()::empty": 1,
    "src/components/Dashboard/widgets/TeleportCodesWidget.vue::try::copyCode::empty": 1,
    "src/components/Dashboard/widgets/TripPlannerWidget.vue::try::loadBindsFromDb::empty": 1,
    "src/components/Dashboard/widgets/TripPlannerWidget.vue::try::loadConfig::empty": 1,
    "src/components/Dashboard/widgets/TripPlannerWidgetConfig.vue::try::loadConfig::empty": 1,
    "src/components/Dashboard/widgets/WordsOfPowerWidget.vue::try::copyWord::empty": 1,
    "src/components/Dashboard/widgets/ZoneNpcsWidget.vue::try::loadConfig::empty": 1,
    "src/components/Dashboard/widgets/ZoneNpcsWidgetConfig.vue::try::loadConfig::empty": 1,
    "src/composables/useChatLiveRefresh.ts::try::handleInsert::empty": 1,
    "src/composables/useTravelConfig.ts::try::loadTravelConfig::empty": 2,
    "src/stores/settingsStore.ts::try::saveSettings::empty": 1,
    "src/stores/settingsStore.ts::try::saveSettingsPatch::empty": 1,
  },
  // Catch logs only, but the enclosing flow still derives a visible warning
  // (prefsWarning / renameWarn) after the try/catch from the follow-up state.
  "post-catch-fallback": {
    "src/components/CharacterPicker.vue::try::handleFollowFailure::backend settings reload failed:": 1,
    "src/components/Settings/GeneralSettings.vue::try::doRename::backend settings reload failed:": 1,
  },
  // Dev-only debug panel actions (src/dev-panel/), not a shipped user flow.
  "dev-panel": {
    "src/dev-panel/tabs/DebugCaptureTab.vue::try::discardCapture::Failed to discard capture:": 1,
    "src/dev-panel/tabs/DebugCaptureTab.vue::try::refreshStatus::Failed to get capture status:": 1,
  },
  // PRE-EXISTING user-action catches that log only (save/update/delete/export)
  // and predate this AST gate; grandfathered so this gate can land without
  // product edits. New action catches must surface the failure; do not add to
  // this category.
  "legacy-silent-action": {
    "src/components/Character/BuildPlanner/AbilityBarSummary.vue::try::onSkillChange::[buildPlanner] Skill change save failed:": 1,
    "src/components/Character/NpcDetailSections/NpcVendorSection.vue::try::saveEdit::[NpcVendorSection] Failed to save vendor gold:": 1,
    "src/components/Crafting/ProjectsTab.vue::try::resolveProject::[crafting] Project resolve failed: | log_startup": 1,
    "src/components/Dashboard/widgets/VendorCouncilWidget.vue::try::saveVendorGold::[VendorCouncilWidget] Failed to save vendor gold:": 1,
    "src/components/Dashboard/widgets/WordsOfPowerWidget.vue::try::addManualWord::Failed to add word of power:": 1,
    "src/components/Dashboard/widgets/WordsOfPowerWidget.vue::try::removeWord::Failed to delete word of power:": 1,
    "src/components/Farming/DatabaseTab.vue::try::removeSource::[database-tab] Failed to remove import source:": 1,
    "src/components/Farming/HistoricalTab.vue::try::deleteSession::[farming] Failed to delete session:": 1,
    "src/components/Farming/HistoricalTab.vue::try::updateSession::[farming] Failed to update session:": 1,
    "src/components/Market/MarketView.vue::try::doExport::Export failed:": 1,
    "src/stores/buildPlannerStore.ts::try::loadPresets::[buildPlanner] Failed to refresh preset list:": 1,
    "src/stores/gameStateStore.ts::try::saveTrackedSkills::[gameStateStore] Failed to save tracked skills:": 1,
  },
};

function buildAllowlist() {
  const map = new Map();
  for (const [category, entries] of Object.entries(ALLOWLIST_BY_CATEGORY)) {
    for (const [key, count] of Object.entries(entries)) {
      if (map.has(key)) {
        throw new Error(`duplicate silence-gate allowlist key: ${key}`);
      }
      map.set(key, { count, category });
    }
  }
  return map;
}

const ALLOWLIST = buildAllowlist();

function maskVueScripts(text) {
  const chars = text.split("");
  for (let i = 0; i < chars.length; i += 1) {
    if (chars[i] !== "\n" && chars[i] !== "\r") chars[i] = " ";
  }
  // Preserve every top-level script block in place so line/column positions
  // match the original SFC; template/CSS text is blanked so it cannot parse
  // as code. Using the Vue SFC compiler's block parse avoids matching
  // `<script>` inside template text/comments and handles raw-text script end
  // tags (mixed case, whitespace, attributes) exactly as browsers/SFC do.
  const { descriptor, errors } = parseSfc(text, {
    filename: "SilenceGate.vue",
  });
  if (errors.length > 0) {
    const detail = errors
      .map((err) => (err && err.message ? err.message : String(err)))
      .join("; ");
    throw new Error(`Vue SFC parse failed: ${detail}`);
  }
  for (const block of [descriptor.script, descriptor.scriptSetup]) {
    if (!block) continue;
    const start = block.loc.start.offset;
    const end = block.loc.end.offset;
    for (let i = start; i < end; i += 1) chars[i] = text[i];
  }
  return chars.join("");
}

function unwrapExpression(node) {
  let cur = node;
  for (;;) {
    if (
      ts.isParenthesizedExpression(cur) ||
      ts.isAwaitExpression(cur) ||
      ts.isAsExpression(cur) ||
      ts.isNonNullExpression(cur) ||
      ts.isTypeAssertionExpression(cur)
    ) {
      cur = cur.expression;
      continue;
    }
    return cur;
  }
}

function unwrapVoidExpressions(node) {
  let cur = node;
  for (;;) {
    const unwrapped = unwrapExpression(cur);
    if (ts.isVoidExpression(unwrapped)) {
      cur = unwrapped.expression;
      continue;
    }
    return unwrapped;
  }
}

function isConsoleReceiver(expr) {
  let cur = expr;
  while (
    ts.isParenthesizedExpression(cur) ||
    ts.isNonNullExpression(cur) ||
    ts.isAsExpression(cur)
  ) {
    cur = cur.expression;
  }
  return ts.isIdentifier(cur) && cur.text === "console";
}

function isConsoleCall(node) {
  if (!ts.isCallExpression(node)) return false;
  const callee = node.expression;
  return ts.isPropertyAccessExpression(callee) && isConsoleReceiver(callee.expression);
}

function isPromiseOrCacheAssignment(node) {
  if (!ts.isBinaryExpression(node)) return false;
  if (node.operatorToken.kind !== ts.SyntaxKind.EqualsToken) return false;
  return (
    ts.isIdentifier(node.left) && /(?:Promise|Cache)/.test(node.left.text)
  );
}

function isNoOpValue(node) {
  const expr = unwrapExpression(node);
  if (ts.isIdentifier(expr) && expr.text === "undefined") return true;
  if (ts.isVoidExpression(expr)) {
    const operand = unwrapExpression(expr.expression);
    return ts.isNumericLiteral(operand) && operand.text === "0";
  }
  return false;
}

function findLogStartupWrappers(sourceFile) {
  const wrappers = new Set();
  const isDirectLogStartupExpression = (raw) => {
    const expr = unwrapVoidExpressions(raw);
    return ts.isCallExpression(expr) && isDirectLogStartup(expr);
  };
  const isWrapperBody = (body) => {
    if (ts.isBlock(body)) {
      const statements = body.statements.filter(
        (stmt) => !ts.isEmptyStatement(stmt),
      );
      return (
        statements.length > 0 &&
        statements.every(
          (stmt) =>
            ts.isExpressionStatement(stmt) &&
            isDirectLogStartupExpression(stmt.expression),
        )
      );
    }
    return isDirectLogStartupExpression(body);
  };
  const record = (name, fn) => {
    if (
      ts.isIdentifier(name) &&
      fn.body &&
      isWrapperBody(fn.body)
    ) {
      wrappers.add(name.text);
    }
  };
  const visit = (node) => {
    if (ts.isFunctionDeclaration(node) && node.name && node.body) {
      record(node.name, node);
    } else if (
      ts.isVariableDeclaration(node) &&
      ts.isIdentifier(node.name) &&
      node.initializer
    ) {
      const init = unwrapExpression(node.initializer);
      if (ts.isArrowFunction(init) || ts.isFunctionExpression(init)) {
        record(node.name, init);
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return wrappers;
}

function isLogStartupExpression(rawExpr, ctx) {
  const expr = unwrapVoidExpressions(rawExpr);
  if (!ts.isCallExpression(expr)) return false;
  if (isDirectLogStartup(expr)) return true;
  if (
    ts.isIdentifier(expr.expression) &&
    ctx &&
    ctx.logWrappers.has(expr.expression.text)
  ) {
    return true;
  }
  if (
    ts.isPropertyAccessExpression(expr.expression) &&
    expr.expression.name.text === "catch"
  ) {
    const recv = unwrapVoidExpressions(expr.expression.expression);
    if (!isDirectLogStartup(recv)) return false;
    const handler = expr.arguments[0];
    return !!handler && classifyHandler(handler, ctx) !== null;
  }
  return false;
}

function classifyExpression(rawExpr, ctx) {
  const wrapped = unwrapExpression(rawExpr);
  const expr = unwrapVoidExpressions(wrapped);
  if (isConsoleCall(expr)) {
    return { kind: "console", message: consoleMessage(expr) };
  }
  if (isLogStartupExpression(expr, ctx)) {
    return { kind: "log", message: "log_startup" };
  }
  if (isPromiseOrCacheAssignment(expr)) {
    return { kind: "cache", name: expr.left.text };
  }
  if (isNoOpValue(wrapped)) return { kind: "noop" };
  return null;
}

function consoleMessage(call) {
  const arg = call.arguments[0];
  if (!arg) return "console";
  if (ts.isStringLiteralLike(arg)) return arg.text;
  if (ts.isTemplateExpression(arg)) return `${arg.head.text}\${...}`;
  return "console-expr";
}

// Signature for a handler/try-catch body that consists only of console calls,
// Promise/Cache resets, empty/bare-return statements, and no-op returns
// (`return undefined;` / `return void 0;`). Return expressions flow through
// the same console/cache/no-op classification. Returns null when the body
// surfaces state, throws, or does other work (not a console-only catch).
function classifyStatements(statements, ctx) {
  const messages = [];
  const cacheResets = [];
  for (const stmt of statements) {
    if (ts.isEmptyStatement(stmt)) continue;
    let expr;
    if (ts.isExpressionStatement(stmt)) {
      expr = stmt.expression;
    } else if (ts.isReturnStatement(stmt)) {
      if (!stmt.expression) continue;
      expr = stmt.expression;
    } else {
      return null;
    }
    const classified = classifyExpression(expr, ctx);
    if (!classified) return null;
    if (classified.kind === "console" || classified.kind === "log") {
      messages.push(classified.message);
    } else if (classified.kind === "cache") {
      cacheResets.push(classified.name);
    }
  }
  if (messages.length === 0 && cacheResets.length === 0) return "empty";
  const parts = [];
  if (messages.length > 0) parts.push(messages.join(" | "));
  if (cacheResets.length > 0) {
    parts.push(`cache-reset:${cacheResets.join(",")}`);
  }
  return parts.join(" -> ");
}

function classifyHandler(rawHandler, ctx) {
  const handler = unwrapExpression(rawHandler);
  if (
    ts.isPropertyAccessExpression(handler) &&
    isConsoleReceiver(handler.expression)
  ) {
    return `console.${handler.name.text}`;
  }
  if (!ts.isArrowFunction(handler) && !ts.isFunctionExpression(handler)) {
    return null;
  }
  if (ts.isBlock(handler.body)) {
    return classifyStatements(handler.body.statements, ctx);
  }
  const classified = classifyExpression(handler.body, ctx);
  if (!classified) return null;
  if (classified.kind === "console" || classified.kind === "log") {
    return classified.message;
  }
  if (classified.kind === "cache") return `cache-reset:${classified.name}`;
  return "empty";
}

function calleeLabel(expr) {
  if (ts.isIdentifier(expr)) return `${expr.text}()`;
  if (ts.isPropertyAccessExpression(expr)) return `${expr.name.text}()`;
  return "(callback)";
}

function enclosingFunctionName(node) {
  let cur = node.parent;
  while (cur) {
    if (ts.isFunctionDeclaration(cur) && cur.name) return cur.name.text;
    if (
      ts.isMethodDeclaration(cur) &&
      cur.name &&
      ts.isIdentifier(cur.name)
    ) {
      return cur.name.text;
    }
    if (
      (ts.isGetAccessorDeclaration(cur) || ts.isSetAccessorDeclaration(cur)) &&
      cur.name &&
      ts.isIdentifier(cur.name)
    ) {
      return cur.name.text;
    }
    if (ts.isArrowFunction(cur) || ts.isFunctionExpression(cur)) {
      const parent = cur.parent;
      if (ts.isVariableDeclaration(parent) && ts.isIdentifier(parent.name)) {
        return parent.name.text;
      }
      if (ts.isPropertyAssignment(parent) && ts.isIdentifier(parent.name)) {
        return parent.name.text;
      }
      if (ts.isCallExpression(parent)) return calleeLabel(parent.expression);
    }
    cur = cur.parent;
  }
  return "(top)";
}

function callName(call) {
  const callee = call.expression;
  if (ts.isIdentifier(callee)) return callee.text;
  if (ts.isPropertyAccessExpression(callee)) return callee.name.text;
  return null;
}

function findCall(node, names, allowBareIdentifier) {
  let hit = null;
  const visit = (child) => {
    if (hit) return;
    if (ts.isCallExpression(child)) {
      const callee = child.expression;
      if (ts.isPropertyAccessExpression(callee) && names.has(callee.name.text)) {
        hit = child;
        return;
      }
      if (
        allowBareIdentifier &&
        ts.isIdentifier(callee) &&
        names.has(callee.text)
      ) {
        hit = child;
        return;
      }
    }
    ts.forEachChild(child, visit);
  };
  visit(node);
  return hit;
}

function containingStatement(node) {
  let cur = node;
  while (cur && !ts.isStatement(cur)) cur = cur.parent;
  return cur || node;
}

function hasPriorFailureCall(statement, beforePos, sourceFile) {
  if (!statement) return false;
  let found = false;
  const visit = (child) => {
    if (found) return;
    if (child.getStart(sourceFile) >= beforePos) return;
    if (ts.isCallExpression(child)) {
      const name = callName(child);
      if (name === "invoke" || name === "then") {
        found = true;
        return;
      }
    }
    ts.forEachChild(child, visit);
  };
  visit(statement);
  return found;
}

function hasChainedThenAfter(node, afterPos, sourceFile) {
  let found = false;
  const visit = (child) => {
    if (found) return;
    if (
      ts.isCallExpression(child) &&
      ts.isPropertyAccessExpression(child.expression) &&
      child.expression.name.text === "then" &&
      child.expression.name.getStart(sourceFile) > afterPos
    ) {
      found = true;
      return;
    }
    ts.forEachChild(child, visit);
  };
  visit(node);
  return found;
}

function isDirectLogStartup(recv) {
  if (!ts.isCallExpression(recv)) return false;
  const callee = recv.expression;
  if (!ts.isIdentifier(callee) || callee.text !== "invoke") return false;
  const command = recv.arguments[0];
  return !!command && ts.isStringLiteralLike(command) && command.text === "log_startup";
}

function promiseCatchExempt(node, recv, sourceFile) {
  // Diagnostic logging invokes are fire-and-forget by design: exempt only
  // when the caught promise is the direct invoke("log_startup") call with no
  // chained work between it and `.catch`.
  if (isDirectLogStartup(recv)) return true;

  // Banner-inside methods surface failures centrally; exempt their receiver
  // only when no earlier invoke()/then() in the statement owns the failure
  // subject and no .then() follows the banner call inside the receiver.
  const banner = findCall(
    recv,
    new Set(["updateViewPrefs", "updateSettings"]),
    true,
  );
  if (banner) {
    const prior = hasPriorFailureCall(
      containingStatement(node),
      banner.getStart(sourceFile),
      sourceFile,
    );
    const trailingThen = hasChainedThenAfter(recv, banner.end, sourceFile);
    if (!prior && !trailingThen) return true;
  }

  // Best-effort display enrichment resolver: the caller presets the fallback
  // value (raw reference) before invoking, so a failed resolve degrades to
  // the correct display by design. The enrichment .then() is the intended
  // work product, so no suffix disqualifier; only an enclosing invoke/then
  // before it takes ownership of the failure.
  const resolve = findCall(recv, new Set(["resolveItem"]), false);
  if (resolve) {
    const prior = hasPriorFailureCall(
      containingStatement(node),
      resolve.getStart(sourceFile),
      sourceFile,
    );
    if (!prior) return true;
  }
  return false;
}

function makeKey(label, kind, fnName, signature) {
  return `${label}::${kind}::${fnName}::${signature}`;
}

export function analyze(label, text, allowlist = ALLOWLIST) {
  const source = label.endsWith(".vue") ? maskVueScripts(text) : text;
  const sourceFile = ts.createSourceFile(
    label,
    source,
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TS,
  );
  const lineOf = (pos) =>
    sourceFile.getLineAndCharacterOfPosition(pos).line + 1;
  const ctx = { logWrappers: findLogStartupWrappers(sourceFile) };
  const candidates = [];

  const visit = (node) => {
    if (
      ts.isCallExpression(node) &&
      ts.isPropertyAccessExpression(node.expression) &&
      node.expression.name.text === "catch"
    ) {
      const handler = node.arguments[0];
      if (handler) {
        const signature = classifyHandler(handler, ctx);
        if (signature !== null) {
          const recv = unwrapExpression(node.expression.expression);
          if (!promiseCatchExempt(node, recv, sourceFile)) {
            const dotPos = node.expression.name.getStart(sourceFile);
            candidates.push({
              line: lineOf(dotPos),
              kind: "promise",
              key: makeKey(
                label,
                "promise",
                enclosingFunctionName(node),
                signature,
              ),
            });
          }
        }
      }
    }
    if (ts.isTryStatement(node) && node.catchClause) {
      const signature = classifyStatements(node.catchClause.block.statements, ctx);
      if (signature !== null) {
        candidates.push({
          line: lineOf(node.catchClause.getStart(sourceFile)),
          kind: "try",
          key: makeKey(
            label,
            "try",
            enclosingFunctionName(node),
            signature,
          ),
        });
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);

  candidates.sort(
    (a, b) => a.line - b.line || a.key.localeCompare(b.key),
  );
  const used = new Map();
  const findings = [];
  for (const candidate of candidates) {
    const allowed = allowlist.get(candidate.key);
    const seen = used.get(candidate.key) || 0;
    if (allowed && seen < allowed.count) {
      used.set(candidate.key, seen + 1);
      continue;
    }
    findings.push({
      line: candidate.line,
      kind: candidate.kind,
      key: candidate.key,
    });
  }
  return findings;
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMain) {
  const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on("line", (line) => {
    if (!line.trim()) return;
    let request;
    try {
      request = JSON.parse(line);
    } catch (err) {
      process.stdout.write(
        `${JSON.stringify({ error: `bad request JSON: ${err.message}` })}\n`,
      );
      return;
    }
    try {
      const findings = analyze(request.label, request.text);
      process.stdout.write(`${JSON.stringify({ findings })}\n`);
    } catch (err) {
      process.stdout.write(
        `${JSON.stringify({ error: err && err.stack ? err.stack : String(err) })}\n`,
      );
    }
  });
}
