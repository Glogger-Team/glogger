/**
 * Regression pins for the shared friendly-name → CDN zone-key resolver.
 * Run: `node --test src/composables/useZoneKeys.test.ts`
 * (no runner dependency — Node ≥24 strips types natively).
 */
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import assert from "node:assert/strict";
import { resolveZoneKey } from "./useZoneKeys.ts";

describe("zone resolution", () => {
  it("resolves a canonical friendly name to its CDN zone key", () => {
    assert.equal(resolveZoneKey("Serbule"), "AreaSerbule");
    assert.equal(resolveZoneKey("Anagoge Island"), "AreaNewbieIsland");
    assert.equal(resolveZoneKey("Phantom Ilmari Desert"), "AreaDesert2");
    assert.equal(resolveZoneKey("Winter Nexus"), "AreaCave2");
    assert.equal(resolveZoneKey("Existential Planes"), "AreaPlanes");
  });

  it("resolves game-state aliases to the same keys", () => {
    assert.equal(resolveZoneKey("Ilmari Desert"), "AreaDesert1");
    assert.equal(resolveZoneKey("Gazluk Plateau"), "AreaGazluk");
    assert.equal(resolveZoneKey("Existential Planes"), "AreaPlanes");
    assert.equal(resolveZoneKey("Winter Nexus"), "AreaCave2");
  });

  it("passes a CDN area key through unchanged", () => {
    assert.equal(resolveZoneKey("AreaRahu"), "AreaRahu");
    assert.equal(resolveZoneKey("AreaDesert2"), "AreaDesert2");
    assert.equal(resolveZoneKey("AreaRahu2"), "AreaRahu2");
  });

  it("returns no key for an unknown or empty name", () => {
    assert.equal(resolveZoneKey("Nowhere Vale"), undefined);
    assert.equal(resolveZoneKey(""), undefined);
    assert.equal(resolveZoneKey(null), undefined);
  });
});
