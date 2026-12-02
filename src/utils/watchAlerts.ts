import type { ChatItemLink } from "../types/database";

/**
 * Extract `[Item: Name]` links from a raw chat message for inline rendering.
 * The alert payload only carries text, so links are recovered from the same
 * message the backend matched — no separate link list rides on the event.
 */
export function watchAlertItemLinks(message: string): ChatItemLink[] {
  const links: ChatItemLink[] = [];
  let searchFrom = 0;
  while (searchFrom < message.length) {
    const start = message.indexOf("[Item: ", searchFrom);
    if (start < 0) break;
    const nameStart = start + "[Item: ".length;
    const end = message.indexOf("]", nameStart);
    if (end < 0) break;
    links.push({
      raw_text: message.slice(start, end + 1),
      item_name: message.slice(nameStart, end),
      item_id: null,
    });
    searchFrom = end + 1;
  }
  return links;
}
