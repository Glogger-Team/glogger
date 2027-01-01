/**
 * Pins for the favor-tier helpers: ordering, at-or-above checks, tier points,
 * display names, and color fallbacks.
 * Run: `node --test src/composables/useFavorTiers.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  FAVOR_TIERS,
  favorBadgeClasses,
  favorColor,
  isTierAtOrAbove,
  pointsToNextTier,
  tierDisplayName,
  tierIndex,
} from "./useFavorTiers.ts";

describe("favor tiers", () => {
  it("orders tiers from SoulMates (0) down to Despised and ranks unknowns last", () => {
    assert.equal(tierIndex("SoulMates"), 0);
    assert.equal(tierIndex("Neutral"), 6);
    assert.equal(tierIndex("Despised"), FAVOR_TIERS.length - 1);
    assert.equal(tierIndex("Unknown"), FAVOR_TIERS.length);
  });

  it("treats lower index as higher rank for isTierAtOrAbove", () => {
    assert.equal(isTierAtOrAbove(null, "Neutral"), false);
    assert.equal(isTierAtOrAbove("SoulMates", "SoulMates"), true);
    assert.equal(isTierAtOrAbove("SoulMates", "Despised"), true);
    assert.equal(isTierAtOrAbove("Neutral", "Friends"), false);
    assert.equal(isTierAtOrAbove("Friends", "Neutral"), true);
    assert.equal(isTierAtOrAbove("Despised", "Despised"), true);
  });

  it("reports points to the next tier and null at max/unknown", () => {
    assert.equal(pointsToNextTier("Despised"), 1800);
    assert.equal(pointsToNextTier("Neutral"), 100);
    assert.equal(pointsToNextTier("LikeFamily"), 1000);
    assert.equal(pointsToNextTier("SoulMates"), null);
    assert.equal(pointsToNextTier("Unknown"), null);
  });

  it("formats multi-word tier display names and passes through others", () => {
    assert.equal(tierDisplayName("SoulMates"), "Soul Mates");
    assert.equal(tierDisplayName("LikeFamily"), "Like Family");
    assert.equal(tierDisplayName("BestFriends"), "Best Friends");
    assert.equal(tierDisplayName("CloseFriends"), "Close Friends");
    assert.equal(tierDisplayName("Neutral"), "Neutral");
    assert.equal(tierDisplayName("Despised"), "Despised");
  });

  it("maps colors/badges with a neutral fallback for unknown tiers", () => {
    assert.equal(favorColor("SoulMates"), "text-purple-400");
    assert.equal(favorColor("Despised"), "text-red-400");
    assert.equal(favorColor("Unknown"), "text-text-secondary");
    assert.equal(
      favorBadgeClasses("Friends"),
      "bg-green-400/20 border-green-400/40 text-green-300",
    );
    assert.equal(
      favorBadgeClasses("Unknown"),
      "bg-surface-elevated border-border-default text-text-muted",
    );
  });
});
