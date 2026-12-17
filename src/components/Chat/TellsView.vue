<template>
  <div class="flex h-full">
    <div
      class="w-62.5 bg-surface-dark border-r border-border-default flex flex-col"
    >
      <div class="p-4 border-b border-border-default">
        <h3 class="display-title m-0">Conversations</h3>
      </div>
      <div class="flex-1 overflow-y-auto p-2">
        <button
          v-for="conv in conversations"
          :key="conv.name"
          class="w-full flex justify-between items-center px-4 py-3 bg-transparent border-none rounded cursor-pointer transition-all mb-1"
          :class="
            selectedConversation === conv.name
              ? 'bg-surface-elevated text-accent-gold'
              : 'text-text-secondary hover:bg-surface-base hover:text-text-primary/70'
          "
          @click="selectConversation(conv.name)"
        >
          <span class="font-medium">{{ conv.name }}</span>
          <span class="text-sm text-text-muted font-mono">{{
            conv.count
          }}</span>
        </button>
        <div
          v-if="conversations.length === 0"
          class="py-8 px-4 text-center text-text-muted"
        >
          <p class="my-1">No conversations yet</p>
          <p class="text-sm text-text-dim">
            Import chat logs to see tell history
          </p>
        </div>
      </div>
    </div>
    <div class="flex-1 flex flex-col overflow-hidden">
      <div
        v-if="selectedConversation"
        class="px-6 py-4 border-b border-border-default flex justify-between items-center bg-surface-base"
      >
        <h2 class="screen-title m-0">{{ selectedConversation }}</h2>
        <div class="flex gap-2">
          <button
            v-if="pendingCount > 0"
            @click="showNewest"
            class="px-3 h-9 bg-surface-elevated border border-accent-gold rounded text-accent-gold text-sm font-medium cursor-pointer transition-all flex items-center hover:bg-border-default"
            title="Show new messages"
          >
            ↓ {{ pendingCount }} new
          </button>
          <button
            @click="reset()"
            :disabled="loading"
            class="w-9 h-9 p-0 bg-surface-elevated border border-border-light rounded text-text-primary text-xl cursor-pointer transition-all flex items-center justify-center hover:bg-border-default hover:border-border-hover disabled:opacity-50 disabled:cursor-not-allowed"
            title="Refresh"
          >
            ⟳
          </button>
        </div>
      </div>
      <div
        v-if="!selectedConversation"
        class="flex-1 flex flex-col items-center justify-center text-text-muted bg-surface-base"
      >
        <p class="my-1">Select a conversation to view messages</p>
      </div>
      <ChatMessageList
        ref="listRef"
        v-else
        :messages="messages"
        :loading="loading"
        :has-more="hasMore"
        :append-pending="insertPendingGate"
        :load-failed="loadFailed"
        :sort-order="sortOrder"
        :date-nav="dateNav"
        @load-more="loadMore"
        @toggle-sort="toggleSort"
      />
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import type { ChatMessage, ChatFilter } from "../../types/database";
import ChatMessageList from "./ChatMessageList.vue";
import { useChatDateNav } from "../../composables/useChatDateNav";
import { useChatRequestGuard } from "../../composables/useChatRequestGuard";
import { useChatLiveRefresh } from "../../composables/useChatLiveRefresh";

const dateNav = useChatDateNav("exclude");
const reqGuard = useChatRequestGuard();

interface Conversation {
  name: string;
  count: number;
}

const selectedConversation = ref<string | null>(null);
const messages = ref<ChatMessage[]>([]);
const listRef = ref<InstanceType<typeof ChatMessageList>>();
const conversations = ref<Conversation[]>([]);
const loading = ref(false);
const hasMore = ref(true);
const loadFailed = ref(false);
const offset = ref(0);
const hasOlderPages = ref(false);
const sortOrder = ref<"asc" | "desc">("desc");
const LIMIT = 100;

const { pendingCount, showNewest, insertEpoch, insertPendingGate, subscribe } =
  useChatLiveRefresh({
    sortOrder,
    hasOlderPages,
    dateNav,
    reset,
    onInsert: () => loadConversations(),
    insertFilter: () =>
      selectedConversation.value
        ? {
            jsonScope: "exclude",
            tellPartner: selectedConversation.value,
          }
        : null,
  });

async function loadConversations() {
  try {
    const convs = await invoke<Array<{ channel: string; count: number }>>(
      "get_tell_conversations",
    );
    conversations.value = convs.map((c) => ({
      name: c.channel,
      count: c.count,
    }));
  } catch (e) {
    console.error("Failed to load conversations:", e);
  }
}

async function selectConversation(name: string) {
  selectedConversation.value = name;
  pendingCount.value = 0;
  hasOlderPages.value = false;
  messages.value = [];
  offset.value = 0;
  hasMore.value = true;
  await loadMessages();
}

async function loadMessages() {
  await subscribe();
  if (!selectedConversation.value) return;

  loading.value = true;
  const generation = reqGuard.begin();
  loadFailed.value = false;
  const wasAppend = offset.value > 0;
  const epoch = insertEpoch.value;
  try {
    const filter: ChatFilter = {
      ...dateNav.filterParams(),
      jsonScope: "exclude",
      tellPartner: selectedConversation.value,
      limit: LIMIT,
      offset: offset.value,
      sortOrder: sortOrder.value,
    };

    const newMessages = await invoke<ChatMessage[]>(
      "get_chat_messages",
      filter,
    );

    if (!reqGuard.isCurrent(generation)) return;
    // An insert invalidates the fetched window's indices: never commit rows or
    // advance offset from a flight that started before that insert.
    if (epoch !== insertEpoch.value) {
      // An insert superseded this flight. Keep the loaded window: the pending
      // pill is the contract for new rows, and reloading page 0 would truncate
      // a multi-page history and yank the reader.
      if (reqGuard.isCurrent(generation)) recoverAfterInsert();
      return;
    }
    if (offset.value === 0) {
      messages.value = newMessages;
    } else {
      messages.value = [...messages.value, ...newMessages];
    }

    hasMore.value = newMessages.length === LIMIT;
    offset.value += newMessages.length;
    // An empty page proves there is no second page, even at exact LIMIT totals.
    if (wasAppend && newMessages.length > 0) hasOlderPages.value = true;
    // A post-insert flight has refreshed the window: appends may resume.
    if (epoch === insertEpoch.value) insertPendingGate.value = false;
  } catch (e) {
    console.error("Failed to load messages:", e);
    if (!reqGuard.isCurrent(generation)) return;
    // Superseded by an insert, or failed during one: preserve the window and
    // rely on the pending pill; only an empty window needs a reload.
    if (epoch !== insertEpoch.value) {
      if (reqGuard.isCurrent(generation)) recoverAfterInsert();
      return;
    }
    // Keep mounted rows: clearing a keep-rows window on failure leaves a false
    // "No messages found". Re-arm More so the page can be retried in-list.
    if (messages.value.length === 0) loadFailed.value = true;
    hasMore.value = true;
    insertPendingGate.value = false;
  } finally {
    if (reqGuard.isCurrent(generation) && epoch === insertEpoch.value)
      loading.value = false;
  }
}

/** An insert superseded a flight. Keep a loaded multi-page window intact: the
 *  pending pill is the contract for new rows, and reloading page 0 here would
 *  truncate it and yank a mid-history reader. Only a window emptied by a
 *  superseded page-0 reset needs a reload, to avoid a false empty claim. */
function recoverAfterInsert() {
  if (messages.value.length === 0) {
    offset.value = 0;
    loadMessages();
    return;
  }
  loading.value = false;
}

function loadMore() {
  if (loading.value || insertPendingGate.value) return;
  // hasOlderPages is set only after a successful append (see loadMessages).
  loadMessages();
}

/** Restart the window at the top (refresh / day / sort changes) */
function reset(keepRows = false) {
  pendingCount.value = 0;
  if (!keepRows) listRef.value?.markDayReset();
  if (!keepRows) messages.value = [];
  hasOlderPages.value = false;
  if (!selectedConversation.value) {
    // handleInsert may have armed the gate/epoch; no flight will clear it now.
    insertPendingGate.value = false;
    return;
  }
  offset.value = 0;
  hasMore.value = true;
  loadMessages();
}

function toggleSort() {
  sortOrder.value = sortOrder.value === "desc" ? "asc" : "desc";
  reset();
}

// Day filter changes reload from the day boundary
watch(
  () => dateNav.activeDay.value,
  () => {
    reset();
  },
);

onMounted(async () => {
  await subscribe();
  dateNav.loadDays();
  loadConversations();
});
</script>
