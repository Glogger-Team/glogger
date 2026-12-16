import { ref } from "vue";

/**
 * A message that clears itself after a TTL, with only the newest message
 * able to be cleared by its own timer: an older timer must not truncate a
 * message written after it.
 */
export function useTransientMessage(defaultTtlMs = 5000) {
  const message = ref("");
  let seq = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function clear() {
    // Bump the sequence so a pending timer becomes a no-op, then drop it.
    seq++;
    if (timer) {
      clearTimeout(timer);
      timer = undefined;
    }
    message.value = "";
  }

  function setMessage(text: string, ttlMs = defaultTtlMs) {
    message.value = text;
    const mySeq = ++seq;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      if (mySeq === seq) {
        message.value = "";
        timer = undefined;
      }
    }, ttlMs);
  }

  return { message, setMessage, clear };
}
