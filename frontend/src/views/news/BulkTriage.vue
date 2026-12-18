<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { NewsSummary } from "@/api/types";
import TopicCheckboxes from "@/components/form/TopicCheckboxes.vue";
import { asApiError, errorMessage } from "@/composables/useAction";
import { runBulk, type BulkSummary } from "@/forms/bulk";
import { useNewsStore } from "@/stores/news";
import { bulkBody, sameSet, type BulkAction } from "./triage";

/**
 * Bulk triage of the selected loaded items, client-side: one triage write per item, at most 4 at a time, with
 * progress, a summary and each failure's reason. Failed items stay selected for another try. `running` tells the
 * list to hold its filters while a run is on; the summary stays shown even when the list is empty.
 */
const props = defineProps<{ items: readonly NewsSummary[] }>();
const selected = defineModel<string[]>({ required: true });
const running = defineModel<boolean>("running", { default: false });
const i18n = useI18n();
const { t } = i18n;
const store = useNewsStore();

const topics = ref<string[]>([]);
const progress = ref({ finished: 0, total: 0 });
const summary = ref<BulkSummary<NewsSummary> | null>(null);

const chosen = computed(() => props.items.filter((n) => selected.value.includes(n.id)));
/** "Select all loaded" skips the rows a triage here took out of the filter. */
const selectable = computed(() => props.items.filter((n) => !store.outOfFilter.has(n.id)));
const allSelected = computed(() => selectable.value.length > 0 && selectable.value.every((n) => selected.value.includes(n.id)));
const topicsDisabled = computed(() => !chosen.value.length || running.value);

function toggleAll() {
  selected.value = allSelected.value ? [] : selectable.value.map((n) => n.id);
}

/** A disabled `<details>` must not open by click or keyboard (Enter / Space fire a click on its summary); closing stays. */
function guardToggle(event: Event) {
  const details = (event.currentTarget as HTMLElement).parentElement as HTMLDetailsElement | null;
  if (topicsDisabled.value && !details?.open) event.preventDefault();
}

async function apply(action: BulkAction) {
  const items = chosen.value;
  if (!items.length || running.value) return;
  running.value = true;
  summary.value = null;
  progress.value = { finished: 0, total: items.length };
  const result = await runBulk(
    items,
    async (item) => {
      const body = bulkBody(item, action);
      if (!body) return "unchanged";
      await store.triage(item.id, body);
      return "done";
    },
    { onProgress: (finished) => (progress.value = { finished, total: items.length }) },
  );
  summary.value = result;
  selected.value = result.failed.map((f) => f.item.id);
  // Only the applied choice is cleared: topics picked after the run started are kept.
  if (action.kind === "addTopics" && !result.failed.length && sameSet(topics.value, action.topics)) topics.value = [];
  running.value = false;
}

const reason = (error: unknown) => errorMessage(asApiError(error), i18n);
</script>

<template>
  <div v-if="items.length || running || summary" class="space-y-2 rounded border border-slate-200 p-3 text-sm dark:border-slate-800" data-test="bulk">
    <div class="flex flex-wrap items-center gap-3">
      <label class="flex items-center gap-2">
        <input type="checkbox" :checked="allSelected" :disabled="!selectable.length || running" data-test="select-all" @change="toggleAll" />
        {{ t("triage.selectAll") }}
      </label>
      <span class="text-slate-500" data-test="selected">{{ t("triage.selected", { n: chosen.length }) }}</span>
      <details class="relative" data-test="bulk-topics">
        <summary
          class="btn cursor-pointer list-none"
          :class="{ 'cursor-not-allowed opacity-50': topicsDisabled }"
          :aria-disabled="topicsDisabled ? 'true' : undefined"
          data-test="bulk-topics-toggle"
          @click="guardToggle"
        >
          {{ t("triage.addTopics") }}
        </summary>
        <div class="absolute z-10 mt-1 w-72 space-y-2 rounded border border-slate-200 bg-white p-2 shadow dark:border-slate-700 dark:bg-slate-900">
          <fieldset :disabled="running">
            <TopicCheckboxes v-model="topics" />
          </fieldset>
          <button
            type="button"
            class="btn-primary"
            :disabled="!topics.length || !chosen.length || running"
            data-test="bulk-add-topics"
            @click="apply({ kind: 'addTopics', topics })"
          >
            {{ t("triage.addTopicsApply", { n: chosen.length }) }}
          </button>
        </div>
      </details>
      <button type="button" class="btn" :disabled="!chosen.length || running" data-test="bulk-ignore" @click="apply({ kind: 'ignore' })">
        {{ t("triage.ignore") }}
      </button>
      <button type="button" class="btn" :disabled="!chosen.length || running" data-test="bulk-restore" @click="apply({ kind: 'restore' })">
        {{ t("triage.restore") }}
      </button>
      <span v-if="running" role="status" data-test="bulk-progress">{{ t("triage.progress", progress) }}</span>
    </div>
    <div v-if="summary" role="status" class="space-y-1" data-test="bulk-summary">
      <p>{{ t("triage.summary", { done: summary.done, unchanged: summary.unchanged, failed: summary.failed.length }) }}</p>
      <ul v-if="summary.failed.length" class="list-disc pl-5">
        <li v-for="f in summary.failed" :key="f.item.id" class="error" data-test="bulk-failure">
          {{ f.item.title }}: {{ reason(f.error) }}
        </li>
      </ul>
    </div>
  </div>
</template>
