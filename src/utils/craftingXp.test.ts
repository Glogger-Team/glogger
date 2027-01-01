/**
 * Pins for crafting XP drop-off scaling.
 * Run: `node --test src/utils/craftingXp.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { xpDropOffMultiplier } from "./craftingXp.ts";

function close(actual: number, expected: number) {
  assert.ok(
    Math.abs(actual - expected) < 1e-12,
    `expected ${expected}, got ${actual}`,
  );
}

describe("xpDropOffMultiplier", () => {
  it("returns full XP when drop-off data is absent", () => {
    assert.equal(xpDropOffMultiplier(50, null), 1);
    assert.equal(xpDropOffMultiplier(50, undefined), 1);
  });

  it("returns full XP at or below the drop-off level", () => {
    assert.equal(xpDropOffMultiplier(0, 25), 1);
    assert.equal(xpDropOffMultiplier(10, 25), 1);
    assert.equal(xpDropOffMultiplier(25, 25), 1);
    assert.equal(xpDropOffMultiplier(-5, 0), 1);
  });

  it("declines linearly over the 55-level span past drop-off", () => {
    close(xpDropOffMultiplier(26, 25), 54 / 55);
    close(xpDropOffMultiplier(52.5, 25), 0.5);
    close(xpDropOffMultiplier(70, 25), 10 / 55);
    // Observed in-game example: recipe level 15, drop-off 25, base 60 XP
    // awards 11 XP at skill level 70.
    close(60 * xpDropOffMultiplier(70, 25), 60 * (1 - 45 / 55));
    close(xpDropOffMultiplier(40, 12.5), 0.5);
  });

  it("reaches zero at drop-off + 55 and never goes negative", () => {
    assert.equal(xpDropOffMultiplier(80, 25), 0);
    assert.equal(xpDropOffMultiplier(81, 25), 0);
    assert.equal(xpDropOffMultiplier(1_000_000, 25), 0);
  });
});
