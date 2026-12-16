/** Metadata for one row inserted into `chat_messages` for the live
 *  `chat-messages-inserted` event. Mirrors `InsertedChatMessage` in
 *  `src-tauri/src/db/chat_commands.rs`. */
export interface ChatInsertedMessage {
  channel: string | null;
  sender: string | null;
  /** Stored UTC SQL timestamp (`YYYY-MM-DD HH:MM:SS`). */
  timestamp: string;
  message: string;
  itemNames: string[];
}

/** Payload of the `chat-messages-inserted` event. `count` is the number of
 *  rows actually inserted; `messages` carries one filter-relevant metadata
 *  entry per inserted row so views can ignore inserts that cannot match their
 *  visible filter. */
export interface ChatMessagesInsertedPayload {
  count: number;
  messages: ChatInsertedMessage[];
}
