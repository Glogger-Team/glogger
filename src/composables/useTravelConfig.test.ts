/**
 * Regression pins for the shared travel-config defaults and casino-portal
 * override. Run: `node --test src/composables/useTravelConfig.test.ts`
 * (no runner dependency — Node ≥24 strips types natively).
 */
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import assert from "node:assert/strict";
import { travelConfigFrom } from "./useTravelConfig.ts";

describe("travel config defaults", () => {
  it("fills every field when nothing is saved and no phase is known", () => {
    assert.deepEqual(travelConfigFrom(undefined, null), {
      primaryBind: null,
      secondaryBind: null,
      mushroomCircle1: null,
      mushroomCircle2: null,
      useTpMachine: false,
      casinoPortal: null,
    });
  });

  it("carries saved binds into the routing payload", () => {
    const config = travelConfigFrom(
      {
        primaryBind: "Red Wing Casino",
        secondaryBind: "Rahu",
        mushroomCircle: "Ilmari",
      },
      null,
    );
    assert.equal(config.primaryBind, "Red Wing Casino");
    assert.equal(config.secondaryBind, "Rahu");
    assert.equal(config.mushroomCircle1, "Ilmari");
    assert.equal(config.mushroomCircle2, null);
  });

  it("keeps the saved TP machine setting", () => {
    assert.equal(
      travelConfigFrom({ useTpMachine: true }, null).useTpMachine,
      true,
    );
    assert.equal(
      travelConfigFrom({ useTpMachine: false }, null).useTpMachine,
      false,
    );
  });
});

describe("travel config casino-portal override", () => {
  it("restricts the portal to the lowercased phase destination", () => {
    assert.equal(travelConfigFrom({}, "NewMoon").casinoPortal, "rahu");
    assert.equal(
      travelConfigFrom({}, "WaxingCrescentMoon").casinoPortal,
      "statehelm",
    );
  });

  it("leaves both casino edges available for an unknown phase", () => {
    assert.equal(travelConfigFrom({}, "UnknownPhase").casinoPortal, null);
    assert.equal(travelConfigFrom({}, null).casinoPortal, null);
  });
});
