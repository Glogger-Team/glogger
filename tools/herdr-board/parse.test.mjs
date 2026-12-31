import assert from "node:assert/strict";
import test from "node:test";

import {
  agentTokensFrom,
  badgeOf,
  branchesFrom,
  classify,
  frontierClaimRefs,
  matchLive,
  ownPrsFrom,
  parseBoard,
  prsFrom,
  ticketsFrom,
  withTitleDate,
} from "./parse.js";

const BOARD = `# Orchestration board — test (updated 2026-01-02)

## 2026-01-03 work

| Track | Worktree | Agent | State |
|---|---|---|---|
| ticket 03 timer identity | \`feature-timer-cache\` | TimerCleanup | worker in flight PR #11 |
| ticket 04 done thing | \`feature-done\` | DoneAgent | **MERGED PR #10** (done) |

## Refreshed ticket frontier

### Unblocked / ready (file-disjoint where noted)
| Ticket | Backlog | Blocked by |
|---|---|---|
| \`feature/issues/03-ready.md\` | ready thing | none |
| \`feature/issues/04-done.md\` | done thing | done — report at \`retired/report.md\` |

### Blocked by dependency or external gate
| Ticket | Backlog | Blocked by |
|---|---|---|
| \`feature/issues/01-loop.md\` | fix the loop | ticket 03 |
| \`feature/issues/02-merged.md\` | old work | merged (#10) |

## Next action
Pick up ticket 05 and rerun the gate.

<!-- board-sync:start -->
## Live snapshot (generated 2026-01-03 00:00 UTC)

**Worktrees (0)**
- none
<!-- board-sync:end -->
`;

test("parseBoard extracts title, dates, tracks, frontier and next action", () => {
  const b = parseBoard(BOARD);
  assert.equal(b.title, "Orchestration board — test (updated 2026-01-02)");
  assert.equal(b.updated, "2026-01-02");
  assert.equal(b.sectionDate, "2026-01-03");
  assert.equal(b.tracksHeading, "2026-01-03 work");
  assert.equal(b.rows.length, 2);

  const first = b.rows[0];
  assert.equal(first.title, "ticket 03 timer identity");
  assert.equal(first.meta, "feature-timer-cache · TimerCleanup");
  assert.equal(first.kind, "working");
  assert.equal(first.badge, "worker in flight PR #11");
  assert.deepEqual(first.prs, ["11"]);
  assert.deepEqual(first.tickets, ["3"]);
  assert.deepEqual(first.agentTokens, ["TimerCleanup"]);
  assert.deepEqual(first.branches, ["feature-timer-cache"]);

  const second = b.rows[1];
  assert.equal(second.badge, "MERGED PR #10");
  assert.equal(second.kind, "done");
  assert.deepEqual(second.prs, ["10"]);

  assert.deepEqual(
    b.frontier.map((g) => g.label),
    ["Unblocked / ready", "Blocked by dependency or external gate"],
  );
  assert.deepEqual(b.frontier[0].rows, [
    {
      ticket: "feature/issues/03-ready.md",
      backlog: "ready thing",
      blockedBy: "none",
      kind: "ready",
      claimRefs: [],
    },
    {
      ticket: "feature/issues/04-done.md",
      backlog: "done thing",
      blockedBy: "done — report at retired/report.md",
      kind: "complete",
      claimRefs: [],
    },
  ]);
  assert.equal(b.frontier[1].rows[1].blockedBy, "merged (#10)");
  assert.equal(b.frontier[1].rows[1].kind, "merged");
  assert.deepEqual(b.frontier[1].rows[1].claimRefs, ["10"]);
  assert.equal(b.nextAction, "Pick up ticket 05 and rerun the gate.");
});

test("parseBoard tolerates a board with no state table", () => {
  const b = parseBoard("# Notes\n\nNothing structured here.\n");
  assert.equal(b.updated, "");
  assert.equal(b.sectionDate, "");
  assert.deepEqual(b.rows, []);
  assert.deepEqual(b.frontier, []);
  assert.equal(b.nextAction, "");
});

test("small parsers: classify, badgeOf, refs", () => {
  assert.equal(classify("**MERGED PR #1** (done)"), "done");
  assert.equal(classify("PR #2 PR-ready, awaiting merge"), "blocked");
  assert.equal(classify("worker in flight"), "working");
  assert.equal(classify("queued after 12"), "idle");
  assert.equal(classify("queued after PR #42 unmerged"), "idle");
  assert.equal(classify("queued PR #42 not merged"), "idle");
  assert.equal(classify("queued never merged"), "idle");
  assert.equal(classify("queued non-merged work"), "idle");
  assert.equal(classify("queued not yet merged"), "idle");
  assert.equal(classify("queued never been merged"), "idle");
  assert.equal(classify("queued isn't merged"), "idle");
  assert.equal(classify("queued not yet been merged"), "idle");
  assert.equal(classify("queued cannot be merged"), "idle");
  assert.equal(classify("queued can't be merged"), "idle");
  assert.equal(classify("queued not fully merged"), "idle");
  assert.equal(classify("queued haven't been merged"), "idle");
  assert.equal(classify("queued after PR #42 merged"), "idle");
  assert.equal(classify("unblocked once PR #42 merged"), "idle");
  assert.equal(classify("queued un-merged work"), "idle");
  assert.equal(classify("**ready to push/PR (full loop)**"), "blocked");
  assert.equal(classify("PR #11 ready to be merged"), "blocked");
  assert.equal(classify("needs to be merged"), "blocked");
  assert.equal(classify("blocked on merged PR #10"), "blocked");
  assert.equal(classify("awaiting merged PR #10"), "blocked");
  assert.equal(classify("worker in flight, rebased on merged main"), "working");
  assert.equal(classify("PR #12 shouldn't be merged"), "unknown");
  assert.equal(
    classify("worker in flight PR #11; rebased on **merged** PR #10"),
    "working"
  );
  assert.equal(
    badgeOf("worker in flight PR #11; rebased on **merged** PR #10"),
    "worker in flight PR #11"
  );
  assert.deepEqual(ownPrsFrom("queued after PR #42 merged"), []);
  assert.deepEqual(ownPrsFrom("blocked on merged PR #10"), []);
  assert.deepEqual(ownPrsFrom("**Queued** after PR #42 merged"), []);
  assert.deepEqual(ownPrsFrom("**PR-ready** after PR #42 merged"), []);
  assert.deepEqual(ownPrsFrom("queued (after PR #42 merged)"), []);
  assert.deepEqual(ownPrsFrom("**Worker** PR #11 after PR #42 merged"), ["11"]);
  assert.deepEqual(ownPrsFrom("worker in flight PR #11"), ["11"]);
  assert.deepEqual(ownPrsFrom("PR #11 PR-ready; rebased on merged PR #10"), ["11"]);
  assert.deepEqual(frontierClaimRefs("merged PR #12 (superseded by #13)"), ["12"]);
  assert.deepEqual(frontierClaimRefs("merged PRs (#10, #11)"), ["10", "11"]);
  assert.deepEqual(frontierClaimRefs("merged both (#10, #11)"), ["10", "11"]);
  assert.deepEqual(frontierClaimRefs("merged (#10); follow-up #99"), ["10"]);
  assert.deepEqual(frontierClaimRefs("merged (#10)"), ["10"]);
  assert.equal(badgeOf("**MERGED PR #7** (done)"), "MERGED PR #7");
  assert.equal(badgeOf("worker in flight PR #11"), "worker in flight PR #11");
  assert.deepEqual(prsFrom("**MERGED PR #673** (done)"), ["673"]);
  assert.deepEqual(prsFrom("worker in flight PR #11"), ["11"]);
  assert.deepEqual(ticketsFrom("ticket 03 timer"), ["3"]);
  assert.deepEqual(ticketsFrom("tickets 05/06/07/08/09/11"), ["5", "6", "7", "8", "9", "11"]);
  assert.deepEqual(branchesFrom("`feature-timer-cache`"), ["feature-timer-cache"]);
  assert.deepEqual(agentTokensFrom("TimerCleanup + BReview14"), ["TimerCleanup", "BReview14"]);
  assert.deepEqual(
    agentTokensFrom("PrePushScope(rate-limited mid-gate)+parent+BReview13"),
    ["PrePushScope", "parent", "BReview13"],
  );
  assert.deepEqual(
    agentTokensFrom("PrePushScope(rate-limited/pass)+parent"),
    ["PrePushScope", "parent"],
  );
});

test("withTitleDate rewrites, appends and preserves line endings", () => {
  const base = "# Board (updated 2026-01-01)\n\n## 2026-01-02 work\n";
  const fixed = withTitleDate(base, "2026-01-02");
  assert.equal(fixed, base.replace("2026-01-01", "2026-01-02"));
  assert.equal(withTitleDate(fixed, "2026-01-02"), null);
  assert.equal(
    withTitleDate("# Board\n## 2026-01-02 work\n", "2026-01-02"),
    "# Board (updated 2026-01-02)\n## 2026-01-02 work\n",
  );
  const crlf = "# Board (updated 2026-01-01)\r\n## 2026-01-02 work\r\n";
  assert.equal(
    withTitleDate(crlf, "2026-01-02"),
    "# Board (updated 2026-01-02)\r\n## 2026-01-02 work\r\n",
  );
  assert.equal(withTitleDate(base, "not-a-date"), null);
  assert.equal(withTitleDate("no heading", "2026-01-02"), null);
});

test("parseBoard strips long bold leads from detail and truncates the badge", () => {
  const board = `# B (updated 2026-01-03)

## 2026-01-03 work

| Track | Worktree | Agent | State |
|---|---|---|---|
| ticket 06 long lead | — | — | **PR #42 PR-ready with a very long parenthetical description that exceeds the badge limit** after text |
`;
  const b = parseBoard(board);
  const row = b.rows[0];
  assert.ok(row.badge.length <= 43 && row.badge.endsWith("…"));
  assert.equal(row.detail, "after text");
  assert.equal(row.kind, "blocked");
  assert.equal(row.meta, "");
});

test("parseBoard strips semicolon detail leads and truncates long details", () => {
  const longTail = "x".repeat(230);
  const board = `# B (updated 2026-01-03)

## 2026-01-03 work

| Track | Worktree | Agent | State |
|---|---|---|---|
| ticket 13 queued | — | — | queued after 15; touches ${longTail} |
| ticket 14 bold semi | — | — | **QUEUED P1**; after 14 |
| ticket 15 long lead | — | — | waiting for the maintainer review before PR-ready |
`;
  const b = parseBoard(board);
  const [queued, boldSemi, longLead] = b.rows;
  assert.ok(longLead.badge.endsWith("…"));
  assert.equal(longLead.kind, "blocked");
  assert.equal(queued.badge, "queued after 15");
  assert.ok(queued.detail.startsWith("touches xxx") && queued.detail.endsWith("…"));
  assert.ok(queued.detail.length <= 190);
  assert.equal(queued.kind, "idle");
  assert.equal(boldSemi.badge, "QUEUED P1");
  assert.equal(boldSemi.detail, "after 14");
});

test("parseBoard fixes frontier fallback columns, duplicate labels and no-### groups", () => {
  const board = `# B (updated 2026-01-03)

## 2026-01-03 work

| Track | State |
|---|---|
| ticket 01 | queued |

## Refreshed ticket frontier

### Two column
| Ticket | Blocked by |
|---|---|
| feature/issues/01-a.md | ticket 01 |

### Same
| Ticket | Backlog | Blocked by |
|---|---|---|
| a | x | none |

### Same (old)
| Ticket | Backlog | Blocked by |
|---|---|---|
| b | y | none |
`;
  const b = parseBoard(board);
  const two = b.frontier.find((g) => g.label === "Two column");
  assert.deepEqual(two.rows, [
    {
      ticket: "feature/issues/01-a.md",
      backlog: "",
      blockedBy: "ticket 01",
      kind: "blocked",
      claimRefs: [],
    },
  ]);
  const same = b.frontier.filter((g) => g.label === "Same");
  assert.equal(same.length, 1);
  assert.deepEqual(
    same[0].rows.map((r) => r.ticket),
    ["a", "b"],
  );

  const noGroups = parseBoard(`# B

## Frontier
| Ticket | Backlog | Blocked by |
|---|---|---|
| c | z | none |
`);
  assert.deepEqual(noGroups.frontier, [
    {
      label: "Frontier",
      rows: [
        {
          ticket: "c",
          backlog: "z",
          blockedBy: "none",
          kind: "ready",
          claimRefs: [],
        },
      ],
    },
  ]);

  const leadAndGrouped = parseBoard(`# B

## Refreshed ticket frontier

| Ticket | Backlog | Blocked by |
|---|---|---|
| lead.md | leading | none |

### Grouped
| Ticket | Backlog | Blocked by |
|---|---|---|
| g.md | grouped | none |
`);
  assert.deepEqual(
    leadAndGrouped.frontier.map((g) => g.label),
    ["Frontier", "Grouped"],
  );
  assert.equal(leadAndGrouped.frontier[0].rows[0].ticket, "lead.md");
});

test("parseBoard picks the last State section and ignores HTML comments in next action", () => {
  const b = parseBoard(`# B (updated 2026-01-02)

## 2026-01-01 old

| Track | State |
|---|---|
| old row | queued |

## 2026-01-02 latest

| Track | State |
|---|---|
| new row | in flight |

## Next action
Do the thing.

<!-- board-sync:start -->
## Live snapshot (generated 2026-01-02 00:00 UTC)
<!-- board-sync:end -->
`);
  assert.deepEqual(
    b.rows.map((r) => r.title),
    ["new row"],
  );
  assert.equal(b.tracksHeading, "2026-01-02 latest");
  assert.equal(b.sectionDate, "2026-01-02");
  assert.equal(b.nextAction, "Do the thing.");
});

test("next action keeps indented/inline marker mentions, cuts only standalone", () => {
  const b = parseBoard(`# B (updated 2026-01-02)

## 2026-01-02 work

| Track | State |
|---|---|
| row | queued |

## Next action
Keep this line.
    <!-- board-sync:start -->
Prose mentioning <!-- board-sync:start --> inline stays.

<!-- board-sync:start -->
## Live snapshot
<!-- board-sync:end -->
`);
  assert.equal(
    b.nextAction,
    "Keep this line.\n    <!-- board-sync:start -->\nProse mentioning <!-- board-sync:start --> inline stays."
  );
});

test("withTitleDate preserves BOM and skips a fenced title example", () => {
  const bomBoard = "\uFEFF# Board (updated 2026-01-01)\n\n## 2026-01-02 work\n";
  const fixed = withTitleDate(bomBoard, "2026-01-02");
  assert.equal(
    fixed,
    "\uFEFF# Board (updated 2026-01-02)\n\n## 2026-01-02 work\n"
  );
  const fencedTitle = "```md\n# Example (updated 2020-01-01)\n```\n\n# Real (updated 2026-01-01)\n";
  assert.equal(
    withTitleDate(fencedTitle, "2026-01-02"),
    "```md\n# Example (updated 2020-01-01)\n```\n\n# Real (updated 2026-01-02)\n"
  );
});

test("parseBoard does not merge tables separated only by a fenced block", () => {
  const board = `# B

## 2026-01-02 work

| Track | State |
|---|---|
| real | queued |
\`\`\`md
example
\`\`\`
| Track | State |
|---|---|
| second | **MERGED PR #10** |
`;
  const b = parseBoard(board);
  assert.deepEqual(
    b.rows.map((r) => [r.title, r.kind]),
    [["second", "done"]]
  );
});

test("parseBoard handles BOM and ignores fenced code examples", () => {
  const board = `\uFEFF# B (updated 2026-01-02)

## 2026-01-02 work

| Track | State |
|---|---|
| real row | queued |

\`\`\`md
## 2026-01-03 template

| Track | State |
|---|---|
| fake row | **MERGED PR #10** |
\`\`\`

## Next action
Do it.

\`\`\`md
<!-- board-sync:start -->
example
\`\`\`
`;
  const b = parseBoard(board);
  assert.equal(b.title, "B (updated 2026-01-02)");
  assert.equal(b.updated, "2026-01-02");
  assert.equal(b.sectionDate, "2026-01-02");
  assert.deepEqual(
    b.rows.map((r) => r.title),
    ["real row"],
  );
  assert.equal(
    b.nextAction,
    "Do it.\n\n```md\n<!-- board-sync:start -->\nexample\n```",
  );
});

const rows = parseBoard(BOARD).rows;

const agent = (address, extra = {}) => ({
  address,
  status: "working",
  tab_name: "1",
  title: "",
  since: 1,
  ...extra,
});

test("matchLive joins by label, name, tab, cwd and agent label", () => {
  const byLabel = matchLive(
    rows,
    [agent("t1")],
    [{ address: "t1", labels: { ticket: "03" } }],
  );
  assert.equal(byLabel.rowAgents[0].address, "t1");
  assert.equal(byLabel.rowAgents[1], null);
  assert.equal(byLabel.links.get("t1"), "ticket 03 timer identity");

  const byName = matchLive(rows, [agent("t2")], [{ address: "t2", name: "TimerCleanup" }]);
  assert.equal(byName.rowAgents[0].address, "t2");

  const byTab = matchLive(
    rows,
    [agent("t3", { tab_name: "ticket 03 timer" })],
    [{ address: "t3" }],
  );
  assert.equal(byTab.rowAgents[0].address, "t3");

  const byCwd = matchLive(
    rows,
    [agent("t4")],
    [{ address: "t4", cwd: "F:/wt/glogger/feature-timer-cache" }],
  );
  assert.equal(byCwd.rowAgents[0].address, "t4");

  const byAgentLabel = matchLive(
    rows,
    [agent("t5")],
    [{ address: "t5", labels: { agent: "DoneAgent" } }],
  );
  assert.equal(byAgentLabel.rowAgents[1].address, "t5");
  assert.equal(byAgentLabel.links.get("t5"), "ticket 04 done thing");

  const bySlashBranch = matchLive(
    rows,
    [agent("t7")],
    [{ address: "t7", labels: { branch: "feature/timer-cache" } }],
  );
  assert.equal(bySlashBranch.rowAgents[0].address, "t7");
});

test("matchLive does not match shared-prefix branches; handles dash worktrees", () => {
  const branchRows = [
    { ...rows[0], branches: ["feature/foo"] },
    { ...rows[1], branches: ["feature/foo-bar"] },
  ];
  const prefixed = matchLive(
    branchRows,
    [agent("a1")],
    [{ address: "a1", cwd: "F:/wt/feature/foo-bar" }],
  );
  assert.equal(prefixed.rowAgents[0], null);
  assert.equal(prefixed.rowAgents[1].address, "a1");

  const dashRows = [{ ...rows[0], branches: ["feature/foo"] }];
  const dashed = matchLive(
    dashRows,
    [agent("a2")],
    [{ address: "a2", cwd: "F:/wt/glogger/feature-foo" }],
  );
  assert.equal(dashed.rowAgents[0].address, "a2");

  const shortRows = [{ ...rows[0], branches: ["fix/a"] }];
  const short = matchLive(
    shortRows,
    [agent("a3")],
    [{ address: "a3", cwd: "F:/wt/fix-a" }],
  );
  assert.equal(short.rowAgents[0].address, "a3");

  const partial = matchLive(
    [{ ...rows[0], branches: ["feature"] }],
    [agent("a4")],
    [{ address: "a4", cwd: "F:/wt/feature/foo" }],
  );
  assert.equal(partial.rowAgents[0], null);

  const nested = matchLive(
    [{ ...rows[0], branches: ["feature/foo"] }],
    [agent("a5")],
    [{ address: "a5", cwd: "F:/wt/feature-foo/sub/dir" }],
  );
  assert.equal(nested.rowAgents[0].address, "a5");

  const dotted = matchLive(
    [{ ...rows[0], branches: ["feature/v1"] }],
    [agent("a6")],
    [{ address: "a6", cwd: "F:/wt/feature/v1.1" }],
  );
  assert.equal(dotted.rowAgents[0], null);

  const dottedAlias = matchLive(
    [{ ...rows[0], branches: ["feature/v1.1"] }],
    [agent("a6b")],
    [{ address: "a6b", cwd: "F:/wt/feature-v11" }],
  );
  assert.equal(dottedAlias.rowAgents[0], null);

  const dottedDash = matchLive(
    [{ ...rows[0], branches: ["feature/v1.1"] }],
    [agent("a6c")],
    [{ address: "a6c", cwd: "F:/wt/feature-v1.1" }],
  );
  assert.equal(dottedDash.rowAgents[0].address, "a6c");

  const longerLabel = matchLive(
    [{ ...rows[0], branches: ["feature/foo"] }],
    [agent("a7")],
    [{ address: "a7", labels: { branch: "feature/foo/extra" } }],
  );
  assert.equal(longerLabel.rowAgents[0], null);

  const underscore = matchLive(
    [{ ...rows[0], branches: ["fix_123"] }],
    [agent("a8")],
    [{ address: "a8", cwd: "F:/wt/fix_123/sub" }],
  );
  assert.equal(underscore.rowAgents[0].address, "a8");
});

test("matchLive ignores unrelated agents and prefers higher scores", () => {
  const none = matchLive(
    rows,
    [agent("t6", { tab_name: "scratch" })],
    [
      {
        address: "t6",
        labels: { where: "03", "herdr.ticket": "03" },
      },
    ],
  );
  assert.deepEqual(none.rowAgents, [null, null]);
  assert.equal(none.links.size, 0);

  // Higher score must win even when its status rank is lower than the
  // lower-score candidate (label match score 4 beats tab match score 3).
  const both = matchLive(
    rows,
    [
      agent("t_low", { status: "blocked", tab_name: "ticket 03" }),
      agent("t_high", { status: "working" }),
    ],
    [
      { address: "t_low", labels: {} },
      { address: "t_high", labels: { ticket: "3" } },
    ],
  );
  assert.equal(both.rowAgents[0].address, "t_high");

  const tieRank = matchLive(
    rows,
    [
      agent("t_work", { status: "working", tab_name: "TimerCleanup" }),
      agent("t_block", { status: "blocked", tab_name: "TimerCleanup" }),
    ],
    [{ address: "t_work" }, { address: "t_block" }],
  );
  assert.equal(tieRank.rowAgents[0].address, "t_block");

  const tieSince = matchLive(
    rows,
    [
      agent("t_old", { status: "working", tab_name: "TimerCleanup", since: 100 }),
      agent("t_new", { status: "working", tab_name: "TimerCleanup", since: 500 }),
    ],
    [{ address: "t_old" }, { address: "t_new" }],
  );
  assert.equal(tieSince.rowAgents[0].address, "t_new");
});
