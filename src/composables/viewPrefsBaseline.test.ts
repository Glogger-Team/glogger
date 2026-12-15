/**
 * Regression pins for the detached viewPrefs baseline helpers: absent keys
 * must not throw (the first-ever-save case) and copies must be detached from
 * source arrays mutated in place.
 * Run: `node --test src/composables/viewPrefsBaseline.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { baselineFor, deepCopy } from "./viewPrefsBaseline.ts";

describe("viewPrefs detached baseline", () => {
  it("returns undefined for an absent key instead of throwing", () => {
    assert.equal(baselineFor(undefined, "new.key"), undefined);
    assert.equal(baselineFor({}, "new.key"), undefined);
    assert.equal(deepCopy(undefined), undefined);
    assert.equal(deepCopy(null), null);
  });

  it("detaches arrays from the source", () => {
    const source = { pins: [{ id: 1 }] };
    const copy = baselineFor<{ pins: { id: number }[] }>(source, "pins");
    source.pins.push({ id: 2 });
    assert.deepEqual(copy, [{ id: 1 }]);
  });
});
