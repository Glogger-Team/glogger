# Quest Turn-in Helper

## Problem Statement

A player has active quests and accepted work orders whose required items are scattered between inventory and vaults, and no reliable way in glogger to tell which of them could be handed in on the next trip. Work-order turn-in support already shipped on main (PR #492): it correlates a work order's Collect objective with owned stock and routes vault pickups before the board. That first pass left real gaps.

The shipped primitive checked only the first Collect objective, matched item names before canonical identity, and assessed each order independently, so one stack shared by two orders could be reported as available twice. Its stock-only check was named after the stronger glossary term Completable (every objective satisfied), which conflated the two meanings; the retained payload is now named CoveredQuest. Objectives without an item name, and non-Collect objectives, were neither reported nor distinguished from covered ones. A snapshot belonging to another character still produced readiness against the wrong storage. Three route consumers each kept their own copy of the route-step display, the friendly-area-to-zone-key map, and the travel-config loader.

Ordinary quests are worse. CDN quest data has no structured turn-in NPC field, and character exports carry only quest keys, not per-objective progress. There is no readiness status for ordinary quests and no route that ends at their turn-in NPC, so the player still cross-references the game, vaults and quest log by hand.

## Solution

A single Rust-owned turn-in-status primitive evaluates every Collect objective of every resolvable supplied quest key against one consolidated stock ledger. It reports item-name, required, owned and missing quantities per objective, lists objectives it cannot verify separately, and marks a quest turn-in-ready when all of its item objectives are covered. Stock is consumed across quest keys in input order, so a stack shared by two ready quests is claimed once. The route builder uses the same coverage rule and consumes stock across orders, producing at most one pickup per vault and required stack.

The route-step display, zone-key mapping and travel-config loader are extracted into shared helpers used by the three existing route consumers and by the new quest route panel. Ordinary quest turn-in readiness uses the same primitive; routing derives the turn-in NPC from a Scripted "Talk to" objective (or "Deliver to" for work orders), resolves it to an area, and returns a clear error when no NPC can be resolved. The frontend shows turn-in-ready status, missing quantities and unverified objectives honestly, guards cross-character snapshots, and surfaces planning errors inline. Glossary wording separates the stock-only condition from the stronger completability claim without losing either meaning.

## User Stories

1. As a player, I want accepted work orders reported as turn-in-ready from the items I hold, so that I can hand in finished orders on my next trip.
2. As a player, I want ordinary active quests reported with the same material check, so that readiness is consistent across everything I can hand in.
3. As a player with several Collect objectives on one quest, I want every objective counted, so that a second required item is not silently ignored.
4. As a player whose required item is held under a display name while the quest uses a CDN internal name, I want canonical item identity compared first, so that readiness is not wrong because of naming.
5. As a player whose item names only match case-insensitively and cannot be resolved canonically, I want that fallback recognised, so that known items still count as held.
6. As a player with an objective that has no item identifier, I want it listed as unverified, so that the helper never guesses from its description.
7. As a player with a non-item objective, I want it listed as unverified rather than passed silently, so that the ready badge means only what the data supports.
8. As a player short on an item, I want the item name and missing quantity shown, so that I know what to go get.
9. As a player whose readiness check fails, I want an inline error instead of an empty list, so that I can tell a failure from "nothing is ready".
10. As a player holding the same stack that two quests require, I want it claimed once, so that I am not told both quests are ready from one stack.
11. As a player whose items are spread across vaults, I want one consolidated stock view, so that readiness reflects what I actually hold rather than one order at a time.
12. As a player viewing another character's snapshot, I want a switch-character prompt instead of readiness, so that I never see materials counted from the wrong character's storage.
13. As a player with a turn-in-ready quest, I want a ready-first ordering option, so that actionable work appears at the top of the list.
14. As a player with no snapshot selected, I want the screen's existing loading and empty states preserved, so that no misleading badge flashes.
15. As a player with a ready quest, I want a plan-turn-in-trip action on the quest detail, so that routing starts from the quest I am looking at.
16. As a player with required items still in vaults, I want one pickup stop per vault holding a needed stack, so that the route tells me where to collect each item.
17. As a player whose required items are all in my inventory, I want no pickup stops, so that the route goes straight to the turn-in.
18. As a player whose item is in a wildcard-area vault, I want it treated as carried stock with no unroutable stop, so that planning does not fail on a virtual zone.
19. As a player with a work order whose required item is split across two vaults, I want one pickup stop per vault, so that the route collects the full stack.
20. As a player with crossed-zone work orders, I want every order's pickups before its own board, so that I never hand in an order before collecting its items.
21. As a player on an ordinary quest, I want its turn-in NPC read from the Scripted "Talk to" objective naming an NPC, so that routing has a destination despite the missing structured NPC field.
22. As a player whose quest has no resolvable turn-in NPC, I want materials shown as ready but the quest reported as unroutable with a clear error, so that I am not sent to a guessed location.
23. As a player on a work order, I want its board location retained as the turn-in destination, so that the shipped work-order behaviour does not regress.
24. As a player planning a trip, I want the route to start from my current area with a sensible fallback, so that it reflects where I am.
25. As a player with known travel methods and a current casino portal, I want the shared travel config applied, so that hop counts stay realistic.
26. As a player looking at a route in the trip planner, inventory consolidation, Statehelm planner or quest detail, I want the same step display everywhere, so that I do not have to relearn it.
27. As a maintainer adding a route producer, I want one shared zone-key map and one shared travel-config loader, so that I do not copy local tables again.
28. As a player whose travel config has an unrecognised area name, I want the Serbule fallback preserved, so that planning still works.
29. As a reader of the glossary, I want turn-in-ready distinguished from completable, so that a stock-only check is never presented as a completion claim.
30. As a maintainer, I want the shipped work-order slice recorded separately from the open ordinary-quest work, so that the backlog does not claim unfinished work is done.
31. As a player with unaccepted work orders represented only by inventory scrolls, I want them excluded from readiness, so that the list stays scoped to accepted work.
32. As a player, I want readiness to refresh when inventory, storage, key set or active character changes, so that I do not have to reload the app.

## Implementation Decisions

- Correlation is owned by the backend. A new command returns one status per resolvable supplied quest key with per-objective item name, required, owned and missing counts, an unverified list, and an optional turn-in zone; unknown keys are skipped. The earlier stock-only command is removed and every caller migrated; its payload type may remain as a data shape but no longer implies completion.
- One consolidated stock ledger is passed to all correlation and routing commands. Entries are consumed across quest keys in input order and across work orders in route-builder order, so a shared stack is claimed once and produces at most one pickup per vault and required stack; a stack split across vaults produces one stop per vault. Fully covered keys commit all claims; partially covered route keys commit only the units they pick up.
- Objective names resolve internal-name first with a display-name fallback; held item names resolve through the shared item resolver. Canonical item identity is compared first, with a case-insensitive raw-name fallback only when canonical resolution is unavailable. Objectives without an item name, with no quantity, and non-Collect objectives go to the unverified list and never count as covered.
- Turn-in-ready means every item objective is covered by held inventory and storage and makes no claim about objectives glogger cannot check. The glossary keeps the stronger Completable meaning for a quest whose every objective is satisfied. No ADR: the distinction is cheap to revise when objective progress becomes available.
- Honest partial output is part of the primitive, not a UI afterthought: missing quantities and unverified objectives are returned for every status, ready or not. Failures are returned as errors and rendered inline by the consumer.
- Readiness is evaluated only for the settings-active character. A snapshot for another character shows a switch-character prompt instead of a status. Inventory-scroll work orders remain outside the accepted-work scope.
- The route builder shares the objective-coverage rule with the status command. Vault stops are grouped per stack and per vault, wildcard-area vault stock is carried, and each work order's pickups precede its own turn-in even when orders cross zones.
- Turn-in location comes from a Scripted "Talk to" or "Deliver to" objective naming an NPC, resolved through the shared resolver to an area name. If no such objective resolves, trip planning returns a clear error and no route.
- Route steps, the friendly-area-to-zone-key map and the travel-config loader are each extracted into one shared frontend module. The three existing consumers and the quest route panel consume the same modules. The shared loader applies the moon-phase casino portal to consumers that previously omitted it, and Statehelm now honours the saved TP-machine setting; known CDN area keys pass through the zone resolver.
- The quest route starts from the mapped current area with a fixed fallback zone, uses the shared travel-config loader including the moon-phase casino portal, and renders through the shared step display. Spec, tickets and backlog entries stay local to the repository; no public issues are filed for this AI work.

## Testing Decisions

- Backend tests assert externally visible outcomes for given quest data, stock and travel config: which quests are ready, which items are missing, which objectives are unverified, and which stops a planned route contains. The scripted NPC lookup is exercised directly because it is the public boundary of that resolver.
- Backend tests cover all-objective coverage, canonical and case-insensitive matching, missing identifiers, non-Collect objectives, stock consumed once across keys and orders, duplicate-vault grouping, wildcard vaults, crossed-zone order ordering, turn-in NPC resolution from Scripted objectives, and the unresolvable-NPC error.
- Frontend pure-logic tests cover the extracted zone mapping and the pure travel-config builder, including a recognised area, an unrecognised name and a moon-phase portal override. The `node --test` files run as a CI gate since #512 (frontend job `Frontend helper tests` step, frontend/runall/push scope, plus `lint:full` locally); the existing Statehelm pure planner-logic tests are the prior art.
- Typecheck plus a focused Quests screen smoke verify UI wiring. The trip solver's existing tests remain in place; no new UI snapshot tests are added for the shared step display.
- Regression coverage for the shipped work-order slice is preserved when callers migrate off the removed command. Markdown lint is run by the integrating pass, not by individual slices.

## Out of Scope

- Per-objective progress, completion timestamps, cooldown state and Statehelm quest tracking.
- Verifying non-item objectives, guessing intent from objective descriptions, and fuzzy item-name matching beyond the documented case-insensitive fallback.
- Characters other than the settings-active character, including readiness for another character's snapshot.
- Unaccepted work orders represented only by inventory scrolls, and quests outside the active and accepted-work sets.
- A claim of Completable from stock data, new database tables or migrations, and changes to the trip solver's graph or travel-method costs.
- Interactive maps, within-zone routing, community API pulls and the other larger backlog efforts.
- Public GitHub issues for this AI work.

## Further Notes

- Main already contains the work-order turn-in slice from PR #492; this plan extends it rather than replacing it. The shipped entry in the backlog and the open ordinary-quest entry must stay separate.
- The glossary described Completable as every objective satisfied while the shipped primitive carrying that name checked stock only. The wording now states the stock-only condition explicitly and keeps the stronger term for genuine completion.
- The Quests screen feature page describes readiness, unverified objectives and the route action; the trip-routing page names its route consumers and documents the active route commands plus the legacy work-order command.
- Tickets live in the local scratch directory, are dependency-ordered, and carry acceptance checkboxes; closing the docs ticket completes this plan.
- A Collect objective with no quantity is reported as unverified and never counts as covered; a work-order trip fails with a named error only when no valid item objective remains. This is an intentional contract change from the earlier stock-only helper.
- Partial coverage is objective-granular: units inside an uncovered objective are produced rather than picked up. Fully covered objectives in a partial order still emit pickups and claim only those units.
- The saved TP-machine setting is honoured by the shared travel-config loader; overriding it with the moon phase would discard a player's explicit choice.
- Readiness evaluates while the Quests pane is hidden because the keep-alive shells stay mounted; the event-driven watch clears stale results when identity or keys change.
- A brief cross-character stock mismatch during login is tolerated: there is no UI path that deliberately shows another character's readiness.
- `node --test` helper pins run through `mise run test:frontend-helpers`; since #512 they are a CI gate (frontend job, frontend/runall/push scope) and part of local `lint:full`, still with no runner dependency (Node strips types natively).
- Tickets are local working notes in a gitignored scratch directory; the merge reference in TODO.md is the acceptance gate, not the ticket checkboxes.
