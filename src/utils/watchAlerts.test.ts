/**
 * Pins for `[Item: Name]` link extraction from watch alert payloads.
 * Run: `node --test src/utils/watchAlerts.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { watchAlertItemLinks } from "./watchAlerts.ts";

describe("watchAlertItemLinks", () => {
  it("returns no links for plain text or malformed markers", () => {
    assert.deepEqual(watchAlertItemLinks(""), []);
    assert.deepEqual(watchAlertItemLinks("just chat text"), []);
    assert.deepEqual(watchAlertItemLinks("[Item: missing close"), []);
    assert.deepEqual(watchAlertItemLinks("[item: Apple]"), []);
    assert.deepEqual(watchAlertItemLinks("[Item:Apple]"), []);
  });

  it("extracts one link with its raw text and null item id", () => {
    assert.deepEqual(
      watchAlertItemLinks("You found [Item: Apple] in the chest."),
      [
        {
          raw_text: "[Item: Apple]",
          item_name: "Apple",
          item_id: null,
        },
      ],
    );
  });

  it("supports spaces and punctuation in item names", () => {
    assert.deepEqual(watchAlertItemLinks("[Item: Rare Sword of Doom]"), [
      {
        raw_text: "[Item: Rare Sword of Doom]",
        item_name: "Rare Sword of Doom",
        item_id: null,
      },
    ]);
    assert.deepEqual(
      watchAlertItemLinks(
        "[Item: Cow: Moo of Calm 7] and [Item: Mycologist's Display #2]",
      ).map((link) => link.item_name),
      ["Cow: Moo of Calm 7", "Mycologist's Display #2"],
    );
  });

  it("extracts multiple links in order, including adjacent links", () => {
    assert.deepEqual(
      watchAlertItemLinks(
        "Looted [Item: Sword] and [Item: Shield] from [Item: Chest]",
      ).map((link) => link.item_name),
      ["Sword", "Shield", "Chest"],
    );
    assert.deepEqual(watchAlertItemLinks("[Item: A][Item: B]"), [
      { raw_text: "[Item: A]", item_name: "A", item_id: null },
      { raw_text: "[Item: B]", item_name: "B", item_id: null },
    ]);
  });

  it("ignores unrelated bracketed text between links", () => {
    assert.deepEqual(
      watchAlertItemLinks("[Item: A] [not a link] [Item: B]").map(
        (link) => link.raw_text,
      ),
      ["[Item: A]", "[Item: B]"],
    );
  });

  it("pins the empty-name marker as an empty item name", () => {
    assert.deepEqual(watchAlertItemLinks("[Item: ]"), [
      { raw_text: "[Item: ]", item_name: "", item_id: null },
    ]);
  });

  it("returns earlier links and stops at a trailing unterminated marker", () => {
    assert.deepEqual(
      watchAlertItemLinks("[Item: First] [Item: Second").map(
        (link) => link.item_name,
      ),
      ["First"],
    );
  });
});
