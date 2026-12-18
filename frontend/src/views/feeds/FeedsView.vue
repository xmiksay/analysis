<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { FeedView, PollResult } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useFeedsStore } from "@/stores/feeds";
import FeedForm from "./FeedForm.vue";
import FeedItem from "./FeedItem.vue";
import { feedError } from "./model";

/** The space's feeds: everyone reads them, editors create, edit, poll now and delete. */
const { t } = useI18n();
const store = useFeedsStore();
const context = useContextStore();
const load = useAction();
const remove = useAction();
const poll = useAction();

/** The feed being edited, `"new"` while creating one, else null. */
const editing = ref<FeedView | "new" | null>(null);
const done = ref("");
/** The feed of the last poll now, and its result. */
const polled = ref<{ id: string; result: PollResult | null } | null>(null);

function onDone(feed: FeedView | null) {
  done.value = feed?.id ?? "";
  editing.value = null;
}

async function onPoll(id: string) {
  polled.value = { id, result: null };
  await poll.run(async () => {
    const result = await store.poll(id);
    if (polled.value?.id === id) polled.value = { id, result };
  });
}

onMounted(() => void load.run(store.load));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.feeds") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.feeds.length }) }}</span>
      <button v-if="context.can('editor') && editing === null" type="button" class="btn ml-auto" data-test="new-feed" @click="editing = 'new'">
        {{ t("feeds.new") }}
      </button>
    </header>
    <FeedForm v-if="editing === 'new'" @done="onDone" @cancel="editing = null" />
    <p v-if="load.message.value" class="error" data-test="error">{{ load.message.value }}</p>
    <p v-if="remove.message.value" class="error" role="alert">{{ remove.message.value }}</p>
    <ul v-if="store.feeds.length" class="divide-y divide-slate-200 dark:divide-slate-800" data-test="feed-list">
      <li v-for="feed in store.feeds" :key="feed.id" class="space-y-2 py-3" :data-test="`feed-${feed.id}`">
        <FeedForm v-if="editing !== null && editing !== 'new' && editing.id === feed.id" :feed="feed" @done="onDone" @cancel="editing = null" />
        <div v-else class="flex flex-wrap items-start gap-3">
          <FeedItem :feed="feed" />
          <span v-if="done === feed.id" class="text-xs text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</span>
          <div v-if="context.can('editor')" class="flex flex-wrap gap-2" data-test="feed-actions">
            <button type="button" class="btn" :disabled="editing !== null" data-test="edit" @click="editing = feed">{{ t("common.edit") }}</button>
            <button type="button" class="btn" :disabled="poll.busy.value" data-test="poll" @click="onPoll(feed.id)">{{ t("feeds.poll") }}</button>
            <ConfirmButton
              :message="t('feeds.confirmDelete', { name: feed.title || feed.url })"
              :disabled="remove.busy.value"
              data-test="delete"
              @confirm="remove.run(() => store.remove(feed.id))"
            >
              {{ t("common.delete") }}
            </ConfirmButton>
          </div>
        </div>
        <template v-if="polled?.id === feed.id">
          <p v-if="poll.busy.value" role="status" class="text-sm text-slate-500">{{ t("feeds.polling") }}</p>
          <p v-else-if="poll.message.value" class="error" role="alert" data-test="poll-error">{{ poll.message.value }}</p>
          <div v-else-if="polled.result" role="status" class="text-sm" data-test="poll-result">
            <p>{{ t("feeds.pollResult", polled.result) }}</p>
            <p v-if="polled.result.error" class="error">{{ t("feeds.pollFailed", { error: feedError(polled.result.error, t) }) }}</p>
          </div>
        </template>
      </li>
    </ul>
    <p v-else-if="!load.busy.value && !load.message.value" class="text-slate-500">{{ t("feeds.none") }}</p>
  </section>
</template>
