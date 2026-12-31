import assert from "node:assert/strict";
import test from "node:test";

import {
  agentTokensFrom,
  badgeOf,
  branchesFrom,
  classify,
  matchLive,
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

### Unblocked / ready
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
    { ticket: "feature/issues/03-ready.md", backlog: "ready thing", blockedBy: "none" },
    {
      ticket: "feature/issues/04-done.md",
      backlog: "done thing",
      blockedBy: "done — report at retired/report.md",
    },
  ]);
  assert.equal(b.frontier[1].rows[1].blockedBy, "merged (#10)");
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
  assert.equal(badgeOf("**MERGED PR #7** (done)"), "MERGED PR #7");
  assert.equal(badgeOf("worker in flight PR #11"), "worker in flight PR #11");
  assert.deepEqual(prsFrom("**MERGED PR #673** (done)"), ["673"]);
  assert.deepEqual(prsFrom("worker in flight PR #11"), ["11"]);
  assert.deepEqual(ticketsFrom("ticket 03 timer"), ["3"]);
  assert.deepEqual(ticketsFrom("tickets 05/06/07/08/09/11"), ["5", "6", "7", "8", "9", "11"]);
  assert.deepEqual(branchesFrom("`feature-timer-cache`"), ["feature-timer-cache"]);
  assert.deepEqual(agentTokensFrom("TimerCleanup + BReview14"), ["TimerCleanup", "BReview14"]);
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
});

test("matchLive ignores unrelated agents and prefers higher scores", () => {
  const none = matchLive(
    rows,
    [agent("t6", { tab_name: "scratch" })],
    [{ address: "t6", labels: { where: "bench" } }],
  );
  assert.deepEqual(none.rowAgents, [null, null]);
  assert.equal(none.links.size, 0);

  const both = matchLive(
    rows,
    [
      agent("t_low", { tab_name: "ticket 03" }),
      agent("t_high", { status: "blocked" }),
    ],
    [
      { address: "t_low", labels: {} },
      { address: "t_high", labels: { ticket: "3" } },
    ],
  );
  assert.equal(both.rowAgents[0].address, "t_high");
});
