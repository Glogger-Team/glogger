/**
 * Pins for recipe currency labels and cost-list formatting.
 * Run: `node --test src/utils/recipeCurrency.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  currencyLabel,
  formatRecipeCost,
  formatRecipeCosts,
} from "./recipeCurrency.ts";

describe("currencyLabel", () => {
  it("maps known CDN currency identifiers to display names", () => {
    assert.equal(currencyLabel("CombatWisdom"), "Combat Wisdom");
    assert.equal(currencyLabel("FaeEnergy"), "Fae Energy");
    assert.equal(currencyLabel("GuildCredits"), "Guild Credits");
    assert.equal(currencyLabel("GlamourCredits"), "Glamour Credits");
  });

  it("splits unknown PascalCase identifiers at word boundaries", () => {
    assert.equal(currencyLabel("CouncilCredits"), "Council Credits");
    assert.equal(currencyLabel("Tier2Tokens"), "Tier2 Tokens");
    assert.equal(currencyLabel("LowerUPPER"), "Lower UPPER");
    assert.equal(currencyLabel("A1B"), "A1 B");
    assert.equal(currencyLabel("Gold"), "Gold");
    assert.equal(currencyLabel("Already spaced"), "Already spaced");
    // Consecutive capitals are intentionally not split (regex only breaks
    // lower/digit → Uppercase); acronym-prefixed unknown labels stay intact.
    assert.equal(currencyLabel("VIPPoints"), "VIPPoints");
  });
});

describe("formatRecipeCost", () => {
  it("appends the display label to the locale-formatted price", () => {
    assert.equal(
      formatRecipeCost({ currency: "CombatWisdom", price: 650 }),
      "650 Combat Wisdom",
    );
    assert.equal(formatRecipeCost({ currency: "Gold", price: 0 }), "0 Gold");
    assert.equal(
      formatRecipeCost({ currency: "GuildCredits", price: 2 }),
      "2 Guild Credits",
    );
  });

  it("uses locale grouping and decimal separators for larger prices", () => {
    assert.equal(
      formatRecipeCost({ currency: "CombatWisdom", price: 6500 }),
      `${(6500).toLocaleString()} Combat Wisdom`,
    );
    assert.equal(
      formatRecipeCost({ currency: "FaeEnergy", price: 2.5 }),
      `${(2.5).toLocaleString()} Fae Energy`,
    );
  });

  it("falls back to split identifiers for unknown currencies", () => {
    assert.equal(
      formatRecipeCost({ currency: "CouncilCredits", price: 12 }),
      "12 Council Credits",
    );
  });
});

describe("formatRecipeCosts", () => {
  it("returns an empty string for missing or empty cost lists", () => {
    assert.equal(formatRecipeCosts(undefined), "");
    assert.equal(formatRecipeCosts(null), "");
    assert.equal(formatRecipeCosts([]), "");
  });

  it("formats a single cost without a separator", () => {
    assert.equal(
      formatRecipeCosts([{ currency: "CombatWisdom", price: 650 }]),
      "650 Combat Wisdom",
    );
  });

  it("joins multiple costs with the middle-dot separator in order", () => {
    assert.equal(
      formatRecipeCosts([
        { currency: "CombatWisdom", price: 650 },
        { currency: "GuildCredits", price: 2 },
      ]),
      "650 Combat Wisdom · 2 Guild Credits",
    );
    assert.equal(
      formatRecipeCosts([
        { currency: "FaeEnergy", price: 1250 },
        { currency: "Gold", price: 5 },
        { currency: "Gold", price: 10 },
      ]),
      `${(1250).toLocaleString()} Fae Energy · 5 Gold · 10 Gold`,
    );
  });
});
