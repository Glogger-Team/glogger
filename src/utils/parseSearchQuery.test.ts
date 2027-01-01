/**
 * Pins for chat search operator parsing and FTS highlight-kind derivation.
 * Run: `node --test src/utils/parseSearchQuery.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { parseSearchQuery } from "./parseSearchQuery.ts";

describe("parseSearchQuery text and operators", () => {
  it("returns an empty result for empty and whitespace-only input", () => {
    const empty = {
      text: "",
      textWords: [],
      termKinds: [],
      rawTokens: [],
    };
    assert.deepEqual(parseSearchQuery(""), empty);
    assert.deepEqual(parseSearchQuery("   "), empty);
  });

  it("collapses whitespace and keeps exact non-prefix words", () => {
    const parsed = parseSearchQuery("  Hello   world  ");
    assert.equal(parsed.text, "Hello world");
    assert.deepEqual(parsed.textWords, ["Hello", "world"]);
    assert.deepEqual(parsed.rawTokens, ["Hello", "world"]);
    assert.deepEqual(parsed.termKinds, [
      { term: "Hello", kind: "exact" },
      { term: "world", kind: "exact" },
    ]);
    assert.equal(parsed.sender, undefined);
    assert.equal(parsed.channel, undefined);
  });

  it("extracts from/in operators case-insensitively and preserves values", () => {
    const parsed = parseSearchQuery("FROM:Bob IN:Group hi");
    assert.equal(parsed.sender, "Bob");
    assert.equal(parsed.channel, "Group");
    assert.equal(parsed.text, "hi");
    assert.deepEqual(parsed.textWords, ["hi"]);
    assert.deepEqual(parsed.rawTokens, ["hi"]);
  });

  it("supports quoted operator values with spaces", () => {
    const parsed = parseSearchQuery(
      'from:"Alice Smith" in:"Global Chat" hello',
    );
    assert.equal(parsed.sender, "Alice Smith");
    assert.equal(parsed.channel, "Global Chat");
    assert.equal(parsed.text, "hello");
    assert.deepEqual(parsed.termKinds, [{ term: "hello", kind: "exact" }]);
  });

  it("uses the last repeated operator and removes all operators from text", () => {
    const parsed = parseSearchQuery("from:Alice from:Bob in:Trade in:Group hi");
    assert.equal(parsed.sender, "Bob");
    assert.equal(parsed.channel, "Group");
    assert.equal(parsed.text, "hi");
  });

  it("leaves empty text and omits absent/empty operator fields", () => {
    assert.deepEqual(parseSearchQuery("from:Alice"), {
      text: "",
      textWords: [],
      termKinds: [],
      rawTokens: [],
      sender: "Alice",
    });
    assert.deepEqual(parseSearchQuery('from:""'), {
      text: "",
      textWords: [],
      termKinds: [],
      rawTokens: [],
    });
  });

  it("collapses whitespace around removed operators", () => {
    const parsed = parseSearchQuery("  hello \t from:Alice \n world  ");
    assert.equal(parsed.text, "hello world");
    assert.deepEqual(parsed.textWords, ["hello", "world"]);
    assert.equal(parsed.sender, "Alice");
  });

  it("requires a word boundary before operator names", () => {
    const parsed = parseSearchQuery("within:Trade");
    assert.equal(parsed.sender, undefined);
    assert.equal(parsed.channel, undefined);
    assert.equal(parsed.text, "within:Trade");
    assert.deepEqual(parsed.termKinds, [
      { term: "within:Trade", kind: "literal" },
    ]);
  });

  it("treats a bare from: as malformed text", () => {
    const parsed = parseSearchQuery("from:");
    assert.equal(parsed.sender, undefined);
    assert.equal(parsed.text, "from:");
    assert.deepEqual(parsed.termKinds, [{ term: "from:", kind: "literal" }]);
  });
});

describe("parseSearchQuery prefixes and phrases", () => {
  it("classifies trailing-star tokens as prefixes", () => {
    const parsed = parseSearchQuery("gorg* hello");
    assert.deepEqual(parsed.rawTokens, ["gorg*", "hello"]);
    assert.deepEqual(parsed.termKinds, [
      { term: "gorg", kind: "prefix" },
      { term: "hello", kind: "exact" },
    ]);
  });

  it("classifies balanced quoted tokens as phrases", () => {
    const parsed = parseSearchQuery('"hello world" tail');
    assert.equal(parsed.text, '"hello world" tail');
    assert.deepEqual(parsed.rawTokens, ['"hello world"', "tail"]);
    assert.deepEqual(parsed.termKinds, [
      { term: "hello world", kind: "phrase" },
      { term: "tail", kind: "exact" },
    ]);
  });

  it("keeps an empty quoted token as a raw token with no term kind", () => {
    const parsed = parseSearchQuery('""');
    assert.equal(parsed.text, '""');
    assert.deepEqual(parsed.rawTokens, ['""']);
    assert.deepEqual(parsed.termKinds, []);
  });

  it("allows operator characters inside quoted phrases but not bare words", () => {
    const quoted = parseSearchQuery('"foo-bar" baz');
    assert.deepEqual(quoted.termKinds, [
      { term: "foo-bar", kind: "phrase" },
      { term: "baz", kind: "exact" },
    ]);

    const bare = parseSearchQuery("hello foo:bar");
    assert.deepEqual(bare.termKinds, [
      { term: "hello", kind: "literal" },
      { term: "foo:bar", kind: "literal" },
    ]);
  });
});

describe("parseSearchQuery malformed-token bail", () => {
  it("marks every word literal when any bare token has an internal star", () => {
    const parsed = parseSearchQuery("hello go*rg");
    assert.deepEqual(parsed.rawTokens, ["hello", "go*rg"]);
    assert.deepEqual(parsed.termKinds, [
      { term: "hello", kind: "literal" },
      { term: "go*rg", kind: "literal" },
    ]);
  });

  it("bails on repeated, leading, and bare stars", () => {
    assert.deepEqual(parseSearchQuery("gorg**").termKinds, [
      { term: "gorg**", kind: "literal" },
    ]);
    assert.deepEqual(parseSearchQuery("*gorg").termKinds, [
      { term: "*gorg", kind: "literal" },
    ]);
    assert.deepEqual(parseSearchQuery("*").termKinds, [
      { term: "*", kind: "literal" },
    ]);
    assert.deepEqual(parseSearchQuery("hello *").termKinds, [
      { term: "hello", kind: "literal" },
      { term: "*", kind: "literal" },
    ]);
  });

  it("bails on an unterminated quote and on mid-word quotes", () => {
    const unterminated = parseSearchQuery('hello "world');
    assert.deepEqual(unterminated.rawTokens, ["hello", '"world']);
    assert.deepEqual(unterminated.termKinds, [
      { term: "hello", kind: "literal" },
      { term: '"world', kind: "literal" },
    ]);

    const midWord = parseSearchQuery('ab"cd"ef');
    assert.deepEqual(midWord.rawTokens, ['ab"cd"ef']);
    assert.deepEqual(midWord.termKinds, [
      { term: 'ab"cd"ef', kind: "literal" },
    ]);
  });

  it("bails on punctuation-only bare and quoted terms", () => {
    assert.deepEqual(parseSearchQuery("...").termKinds, [
      { term: "...", kind: "literal" },
    ]);
    assert.deepEqual(parseSearchQuery('"..."').termKinds, [
      { term: "...", kind: "literal" },
    ]);
  });

  it("keeps alphanumeric tokens valid and turns valid prefixes literal when bailed", () => {
    assert.deepEqual(parseSearchQuery("100% spam!!!").termKinds, [
      { term: "100%", kind: "exact" },
      { term: "spam!!!", kind: "exact" },
    ]);
    assert.deepEqual(parseSearchQuery('"100%"').termKinds, [
      { term: "100%", kind: "phrase" },
    ]);

    const mixed = parseSearchQuery("gorg* hello go*rg");
    assert.deepEqual(mixed.termKinds, [
      { term: "gorg", kind: "literal" },
      { term: "hello", kind: "literal" },
      { term: "go*rg", kind: "literal" },
    ]);
  });
});
