/**
 * Pure pager arithmetic pins — `node --test` (Node ≥24 strips types natively).
 * Run via: mise run test:frontend-helpers
 */
// @ts-ignore: no @types/node on purpose (see sibling helper tests)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see sibling helper tests)
import assert from "node:assert/strict";
import {
  capturePagerSnapshot,
  classifyChange,
  computeHeightDelta,
  deferredReplayScrollTop,
  restoreScrollTop,
  selectAnchorRow,
  shouldReplayDeferred,
  type RowBox,
} from "./chatPager.ts";

const rows = (pairs: Array<[string, number]>): RowBox[] =>
  pairs.map(([id, top]) => ({ id, top }));

describe("chatPager: top-follower snap", () => {
  it("snaps a <200px reader to the top on a page-0 replacement", () => {
    const before = rows([
      ["a", 0],
      ["b", 100],
      ["c", 200],
    ]);
    const snap = capturePagerSnapshot(120, before, true);
    assert.equal(restoreScrollTop(snap, before), 0);
  });

  it("does not snap when topSnap is off (prepend)", () => {
    const before = rows([
      ["b", 100],
      ["c", 200],
    ]);
    const snap = capturePagerSnapshot(120, before, false);
    const after = rows([
      ["a", 0],
      ["b", 100],
      ["c", 200],
    ]);
    assert.equal(restoreScrollTop(snap, after), 120);
  });
});

describe("chatPager: exact anchor and predecessor fallback", () => {
  it("preserves the mid-list reader by exact row after height above grows", () => {
    const before = rows([
      ["a", 0],
      ["b", 100],
      ["c", 200],
    ]);
    const snap = capturePagerSnapshot(250, before, false);
    assert.equal(snap.anchorId, "c");
    const after = rows([
      ["a", 0],
      ["b", 100],
      ["c", 320],
      ["d", 420],
    ]);
    assert.equal(restoreScrollTop(snap, after), 370);
  });

  it("uses the nearest preserved predecessor when the anchor row dropped", () => {
    const snap = {
      scrollTop: 250,
      anchorId: "gone",
      anchorTop: 0,
      rowTops: new Map([
        ["a", 0],
        ["b", 100],
        ["c", 200],
      ]),
      prevIds: new Set(["a", "b", "c"]),
      topSnap: false,
    };
    const after = rows([
      ["a", 0],
      ["b", 100],
      ["d", 300],
    ]);
    assert.equal(restoreScrollTop(snap, after), 250);
  });

  it("resets to top only on a wholesale change with no preserved row", () => {
    const snap = capturePagerSnapshot(
      250,
      rows([
        ["a", 0],
        ["b", 100],
      ]),
      false,
    );
    assert.equal(
      restoreScrollTop(
        snap,
        rows([
          ["x", 0],
          ["y", 100],
        ]),
      ),
      0,
    );
  });
});

describe("chatPager: change classification and height inputs", () => {
  it("classifies a prepend by preserved tail and a replacement by changed head", () => {
    assert.equal(classifyChange(["b", "c"], ["a", "b", "c"], true), "prepend");
    assert.equal(
      classifyChange(["a", "b", "c"], ["x", "y", "z"], true),
      "replace",
    );
    assert.equal(classifyChange(["a", "b"], ["a", "b", "c"], true), "append");
    assert.equal(classifyChange(["a"], ["x", "a"], false), "fresh");
  });

  it("computes the inserted height delta for prepend correction", () => {
    assert.equal(computeHeightDelta(400, 520), 120);
  });
});

describe("chatPager: prepend shift and desc replacement", () => {
  it("shifts a prepend-anchored reader by the inserted height", () => {
    const before = rows([
      ["b", 100],
      ["c", 200],
    ]);
    const snap = capturePagerSnapshot(150, before, false);
    const after = rows([
      ["a", 0],
      ["b", 100],
      ["c", 300],
    ]);
    assert.equal(restoreScrollTop(snap, after), 250);
  });

  it("desc replacement shifts by inserted top height and ignores the dropped tail", () => {
    const before = rows([
      ["a", 0],
      ["b", 100],
      ["c", 200],
      ["d", 300],
    ]);
    const snap = capturePagerSnapshot(250, before, true);
    assert.equal(selectAnchorRow(before, 250)?.id, "d");
    const after = rows([
      ["x", 0],
      ["y", 100],
      ["c", 300],
      ["d", 400],
    ]);
    // topSnap would snap this reader; a genuine replacement with scrollTop>200
    // must shift by the 100px inserted above c, not by the dropped tail.
    const shifted = restoreScrollTop(snap, after, false);
    assert.equal(shifted, 350);
  });

  it("is symmetric across sort orders — the policy never inspects sort", () => {
    const before = rows([
      ["newest", 0],
      ["mid", 100],
      ["oldest", 200],
    ]);
    const snap = capturePagerSnapshot(250, before, false);
    const after = rows([
      ["newer", 0],
      ["newest", 100],
      ["mid", 200],
      ["oldest", 300],
    ]);
    const desc = restoreScrollTop(snap, [...after].reverse(), false);
    const asc = restoreScrollTop(snap, after, false);
    assert.equal(desc, asc);
    assert.equal(classifyChange(["mid"], ["newer", "mid"], true), "prepend");
    assert.equal(classifyChange(["mid"], ["oldest", "mid"], true), "prepend");
  });
});

describe("chatPager: hidden deferred replay", () => {
  it("replays only when the container has layout and uses the same policy", () => {
    const snap = capturePagerSnapshot(
      150,
      rows([
        ["b", 100],
        ["c", 200],
      ]),
      false,
    );
    assert.equal(shouldReplayDeferred(snap, false), false);
    assert.equal(shouldReplayDeferred(snap, true), true);
    assert.equal(
      deferredReplayScrollTop(
        snap,
        rows([
          ["a", 0],
          ["b", 100],
          ["c", 300],
        ]),
      ),
      250,
    );
  });
});
