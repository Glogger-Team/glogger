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
  it("classifies a prepend by preserved tail and a plain-tab replacement by changed head", () => {
    assert.equal(classifyChange(["b", "c"], ["a", "b", "c"], true), "prepend");
    // Plain tabs pass no window start: a keep-rows page-0 refresh that
    // changes the head is a replacement the caller must anchor-restore,
    // even when its shape also looks like a prepend.
    assert.equal(
      classifyChange(["a", "b", "c"], ["x", "y", "z"], false),
      "replace",
    );
    assert.equal(classifyChange(["a"], ["x", "a"], false), "replace");
    assert.equal(classifyChange(["a", "b"], ["a", "b", "c"], false), "append");
  });

  it("never classifies a prepend for a caller that cannot prepend", () => {
    assert.equal(classifyChange(["b", "c"], ["a", "b", "c"], false), "replace");
    // Windowed wholesale changes arrive clear-then-load, so a changed head
    // without the prepend tail shape is the append fallthrough, not replace.
    assert.equal(
      classifyChange(["a", "b", "c"], ["x", "y", "z"], true),
      "append",
    );
    assert.equal(classifyChange(["a", "b"], ["a", "b", "c"], true), "append");
    assert.equal(classifyChange([], ["a"], true), "fresh");
    assert.equal(classifyChange(["a"], [], false), "fresh");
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
    // A genuine replacement reader past the 200px snap threshold shifts by
    // the 100px inserted above c, not by the dropped tail.
    assert.equal(snap.topSnap, true);
    assert.equal(restoreScrollTop(snap, after), 350);
  });

  it("is symmetric across sort orders — the policy never inspects sort", () => {
    // Ascending layout: a,b,c top-to-bottom; inserting x above the window
    // pushes every preserved row down 100px.
    const ascSnap = capturePagerSnapshot(
      150,
      rows([
        ["a", 0],
        ["b", 100],
        ["c", 200],
      ]),
      false,
    );
    assert.equal(ascSnap.anchorId, "c");
    const asc = restoreScrollTop(
      ascSnap,
      rows([
        ["x", 0],
        ["a", 100],
        ["b", 200],
        ["c", 300],
      ]),
      false,
    );
    // Descending layout: the same ids in reverse DOM order, so the row at
    // the viewport top is a different message; inserting x above the window
    // (DOM beginning) still shifts the reader by exactly the inserted height.
    const descSnap = capturePagerSnapshot(
      150,
      rows([
        ["c", 0],
        ["b", 100],
        ["a", 200],
      ]),
      false,
    );
    assert.equal(descSnap.anchorId, "a");
    const desc = restoreScrollTop(
      descSnap,
      rows([
        ["x", 0],
        ["c", 100],
        ["b", 200],
        ["a", 300],
      ]),
      false,
    );
    assert.equal(asc, 250);
    assert.equal(desc, asc);
    // Classification is a shape test over ids only, in either sort order.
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
