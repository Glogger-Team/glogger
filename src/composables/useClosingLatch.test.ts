// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { useClosingLatch } from "./useClosingLatch.ts";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("useClosingLatch", () => {
  it("latches, self-heals, and runs the heal callback", async () => {
    let healed = 0;
    const latch = useClosingLatch(20, () => healed++);
    latch.latch();
    assert.equal(latch.latched.value, true);
    await wait(10);
    assert.equal(latch.latched.value, true);
    await wait(25);
    assert.equal(latch.latched.value, false);
    assert.equal(healed, 1);
  });

  it("a stale timer never clears a newer latch", async () => {
    const latch = useClosingLatch(30);
    latch.latch();
    await wait(20);
    // Re-latch: the first timer is due in 10ms and must be cancelled.
    latch.latch();
    await wait(15);
    assert.equal(
      latch.latched.value,
      true,
      "stale timer cleared the new latch",
    );
    await wait(25);
    assert.equal(latch.latched.value, false);
  });

  it("reset clears the latch and the pending timer", async () => {
    let healed = 0;
    const latch = useClosingLatch(20, () => healed++);
    latch.latch();
    latch.reset();
    assert.equal(latch.latched.value, false);
    await wait(30);
    assert.equal(healed, 0, "reset must cancel the heal timer");
  });
});
