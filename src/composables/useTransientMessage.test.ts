// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { useTransientMessage } from "./useTransientMessage.ts";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("useTransientMessage", () => {
  it("clears itself after the TTL", async () => {
    const m = useTransientMessage();
    m.setMessage("first", 20);
    assert.equal(m.message.value, "first");
    await wait(30);
    assert.equal(m.message.value, "");
  });

  it("an older timer never truncates a newer message", async () => {
    const m = useTransientMessage();
    m.setMessage("first", 20);
    await wait(10);
    m.setMessage("second", 40);
    // At t=20 the first timer is due; it must not clear "second".
    await wait(15);
    assert.equal(m.message.value, "second");
    await wait(30);
    assert.equal(m.message.value, "");
  });

  it("clear cancels the pending timer", async () => {
    const m = useTransientMessage();
    m.setMessage("first", 20);
    m.clear();
    assert.equal(m.message.value, "");
    await wait(10);
    m.setMessage("second", 20);
    await wait(15);
    assert.equal(
      m.message.value,
      "second",
      "stale timer cleared the new message",
    );
  });
});
