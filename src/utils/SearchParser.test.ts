/**
 * Pins for the unified SearchParser query parser and matching helpers.
 * Run: `node --test src/utils/SearchParser.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  combineFields,
  getFilter,
  getFilters,
  getNegatedFilters,
  getTextQuery,
  isEmptyQuery,
  isFilterOnly,
  matchesQuery,
  parseQuery,
} from "./SearchParser.ts";

describe("parseQuery free text and phrases", () => {
  it("returns an empty query for empty and whitespace-only input", () => {
    const empty = {
      textTerms: [],
      exactPhrases: [],
      filters: [],
      negations: [],
    };
    assert.deepEqual(parseQuery(""), empty);
    assert.deepEqual(parseQuery(" \t "), empty);
    assert.equal(isEmptyQuery(parseQuery("")), true);
  });

  it("splits plain terms, lowercases them, and ignores extra whitespace", () => {
    const q = parseQuery("  Sword   Shield \t Axe  ");
    assert.deepEqual(q.textTerms, ["sword", "shield", "axe"]);
    assert.deepEqual(q.exactPhrases, []);
    assert.deepEqual(q.filters, []);
    assert.deepEqual(q.negations, []);
    assert.equal(isEmptyQuery(q), false);
    assert.equal(isFilterOnly(q), false);
  });

  it("collects trimmed lowercase quoted phrases and ignores empty quotes", () => {
    const q = parseQuery('"Iron Blade"  sword "  Fire  " ""');
    assert.deepEqual(q.exactPhrases, ["iron blade", "fire"]);
    assert.deepEqual(q.textTerms, ["sword"]);
  });

  it("splits adjacent unquoted tokens and quoted phrases without spaces", () => {
    const q = parseQuery('foo"bar baz"qux');
    assert.deepEqual(q.exactPhrases, ["bar baz"]);
    assert.deepEqual(q.textTerms, ["foo", "qux"]);
  });

  it("keeps an unterminated quoted phrase and ignores a lone quote", () => {
    assert.deepEqual(parseQuery('"open phrase').exactPhrases, ["open phrase"]);
    assert.deepEqual(parseQuery('"').exactPhrases, []);
  });
});

describe("parseQuery structured filters", () => {
  it("parses every known filter kind case-insensitively", () => {
    const q = parseQuery(
      "TYPE:Item Skill:Sword Area:Serbule Keyword:Food Has:Recipe Slot:MainHand Name:Iron",
    );
    assert.deepEqual(q.filters, [
      { kind: "type", value: "item" },
      { kind: "skill", value: "sword" },
      { kind: "area", value: "serbule" },
      { kind: "keyword", value: "food" },
      { kind: "has", value: "recipe" },
      { kind: "slot", value: "mainhand" },
      { kind: "name", value: "iron" },
    ]);
    assert.deepEqual(q.textTerms, []);
    assert.deepEqual(q.negations, []);
    assert.equal(isFilterOnly(q), true);
    assert.equal(isEmptyQuery(q), false);
  });

  it("keeps unknown keys, missing values, and leading colons as text", () => {
    const q = parseQuery("foo:bar type: :foo name:");
    assert.deepEqual(q.textTerms, ["foo:bar", "type:", ":foo", "name:"]);
    assert.deepEqual(q.filters, []);
  });

  it("splits only on the first colon in a filter value", () => {
    assert.deepEqual(parseQuery("name:a:b").filters, [
      { kind: "name", value: "a:b" },
    ]);
  });

  it("routes negated filters into negations and preserves multi-filter order", () => {
    const q = parseQuery(
      "sword -type:item skill:Sword -has:Recipe level:10-20",
    );
    assert.deepEqual(q.textTerms, ["sword"]);
    assert.deepEqual(q.filters, [
      { kind: "skill", value: "sword" },
      { kind: "level", min: 10, max: 20 },
    ]);
    assert.deepEqual(q.negations, [
      { kind: "type", value: "item" },
      { kind: "has", value: "recipe" },
    ]);
  });

  it("keeps dash-prefixed tokens as text when they do not name a filter", () => {
    assert.deepEqual(parseQuery("-stray").textTerms, ["-stray"]);
    assert.deepEqual(parseQuery("-").textTerms, ["-"]);
    assert.deepEqual(parseQuery("-foo:bar").textTerms, ["-foo:bar"]);
    assert.deepEqual(parseQuery("-type:").textTerms, ["-type:"]);
    assert.deepEqual(parseQuery("--type:item").textTerms, ["--type:item"]);
  });
});

describe("parseQuery level ranges", () => {
  function levelFilter(input: string) {
    const filter = parseQuery(input).filters[0];
    if (!filter || filter.kind !== "level") {
      throw new Error(`expected level filter for ${input}`);
    }
    return filter;
  }

  it("parses exact, bounded, half-bounded, and open ranges", () => {
    assert.deepEqual(levelFilter("level:30"), {
      kind: "level",
      min: 30,
      max: 30,
    });
    assert.deepEqual(levelFilter("level:30-50"), {
      kind: "level",
      min: 30,
      max: 50,
    });

    const lowerOnly = levelFilter("level:30-");
    assert.equal(lowerOnly.min, 30);
    assert.equal(lowerOnly.max, undefined);

    const upperOnly = levelFilter("level:-50");
    assert.equal(upperOnly.min, undefined);
    assert.equal(upperOnly.max, 50);

    const open = levelFilter("level:-");
    assert.equal(open.min, undefined);
    assert.equal(open.max, undefined);
  });

  it("falls back to text for a non-numeric exact level or negation", () => {
    assert.deepEqual(parseQuery("level:abc").textTerms, ["level:abc"]);
    assert.deepEqual(parseQuery("level:abc").filters, []);
    assert.deepEqual(parseQuery("-level:abc").textTerms, ["-level:abc"]);
    assert.deepEqual(parseQuery("-level:abc").negations, []);
  });

  it("drops only the unparsable side of a half-valid range", () => {
    const badMax = levelFilter("level:30-abc");
    assert.equal(badMax.min, 30);
    assert.equal(badMax.max, undefined);

    const badMin = levelFilter("level:abc-50");
    assert.equal(badMin.min, undefined);
    assert.equal(badMin.max, 50);
  });
});

describe("query helper accessors", () => {
  const q = parseQuery(
    'sword "iron blade" type:item skill:Sword skill:Staff -type:junk -skill:magic',
  );

  it("combines text terms and phrases in order", () => {
    assert.equal(getTextQuery(q), "sword iron blade");
    assert.equal(getTextQuery(parseQuery("")), "");
  });

  it("finds first, all, and negated filters by kind", () => {
    assert.deepEqual(getFilter(q, "type"), { kind: "type", value: "item" });
    assert.equal(getFilter(q, "area"), undefined);
    assert.deepEqual(getFilters(q, "skill"), [
      { kind: "skill", value: "sword" },
      { kind: "skill", value: "staff" },
    ]);
    assert.deepEqual(getNegatedFilters(q, "skill"), [
      { kind: "skill", value: "magic" },
    ]);
    assert.deepEqual(getNegatedFilters(q, "type"), [
      { kind: "type", value: "junk" },
    ]);
  });

  it("distinguishes empty, text-only, and filter-only queries", () => {
    assert.equal(isEmptyQuery(parseQuery("")), true);
    assert.equal(isEmptyQuery(parseQuery("sword")), false);
    assert.equal(isEmptyQuery(parseQuery('"phrase"')), false);
    assert.equal(isEmptyQuery(parseQuery("-type:item")), false);

    assert.equal(isFilterOnly(parseQuery("type:item")), true);
    assert.equal(isFilterOnly(parseQuery("-type:item")), true);
    assert.equal(isFilterOnly(parseQuery("sword type:item")), false);
    assert.equal(isFilterOnly(parseQuery('"phrase" type:item')), false);
    assert.equal(isFilterOnly(parseQuery("sword")), false);
    assert.equal(isFilterOnly(parseQuery("")), false);
  });
});

describe("matchesQuery and combineFields", () => {
  it("matches all terms and phrases case-insensitively", () => {
    const q = parseQuery('"Iron Blade" sword');
    assert.equal(matchesQuery("Sword of the Iron Blade", q), true);
    assert.equal(matchesQuery("Iron Blade", q), false);
    assert.equal(matchesQuery("Sword of Fire", q), false);
  });

  it("treats an empty query as matching any text and ignores filters", () => {
    assert.equal(matchesQuery("anything", parseQuery("")), true);
    assert.equal(matchesQuery("anything", parseQuery("type:item")), true);
  });

  it("joins non-empty fields with spaces and preserves their case", () => {
    assert.equal(
      combineFields("Sword", null, undefined, "", "Iron", "Blade"),
      "Sword Iron Blade",
    );
    assert.equal(combineFields(), "");
    assert.equal(combineFields(null, undefined, ""), "");
  });
});
