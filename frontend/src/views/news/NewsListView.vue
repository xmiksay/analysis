<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import NewsItem from "@/components/content/NewsItem.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { NEWS_SORTS, NEWS_STATUSES } from "@/content/enums";
import { useContextStore } from "@/stores/context";
import { useFeedsStore } from "@/stores/feeds";
import { useNewsStore } from "@/stores/news";
import BulkTriage from "./BulkTriage.vue";
import { NEWS_FILTERS, newsQuery } from "./filters";
import TriagePanel from "./TriagePanel.vue";

const { t } = useI18n();
const store = useNewsStore();
const feeds = useFeedsStore();
const context = useContextStore();
const { filters, apply, onFilters } = useQueryFilters(NEWS_FILTERS);
const { topicOptions, tagOptions, enumOptions } = useFilterOptions();
const load = useAction();
const more = useAction();

/** Editors triage: inline per item, or the selected items in bulk. */
const canEdit = computed(() => context.can("editor"));
const selected = ref<string[]>([]);
/** The item whose triage form is open. */
const triaging = ref<string | null>(null);
/** A bulk run is on: the filters, the selection and the inline triage wait for it. */
const bulkRunning = ref(false);

const fields = computed<FilterField[]>(() => [
  { key: "q", label: t("filters.q") },
  { key: "status", label: t("filters.status"), options: enumOptions(NEWS_STATUSES, "newsStatus") },
  { key: "topic", label: t("filters.topic"), options: topicOptions.value },
  { key: "tag", label: t("filters.tag"), options: tagOptions.value },
  { key: "feed", label: t("filters.feed"), options: feeds.feeds.map((f) => ({ value: f.id, label: feeds.label(f) })) },
  { key: "domain", label: t("filters.domain") },
  { key: "sort", label: t("filters.sort"), options: enumOptions(NEWS_SORTS, "newsSort"), required: true },
]);

function toggle(id: string, on: boolean) {
  selected.value = on ? [...selected.value, id] : selected.value.filter((s) => s !== id);
}

onFilters((f) => {
  selected.value = [];
  triaging.value = null;
  void load.run(() => store.load(newsQuery(f)));
});
onMounted(() => feeds.load().catch(() => undefined));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.news") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
      <RouterLink v-if="canEdit" to="/new/news" class="btn ml-auto" data-test="new-news">{{ t("news.new") }}</RouterLink>
    </header>
    <FilterBar :fields="fields" :model-value="filters" :disabled="bulkRunning" @update:model-value="apply" />
    <BulkTriage v-if="canEdit" v-model="selected" v-model:running="bulkRunning" :items="store.items" />
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800">
      <li v-for="n in store.items" :key="n.id" class="space-y-2 py-3" :data-test="`row-${n.id}`">
        <p v-if="store.outOfFilter.has(n.id)" class="text-xs text-amber-700 dark:text-amber-400" data-test="out-of-filter">
          {{ t("triage.outOfFilter") }}
        </p>
        <div class="flex items-start gap-3" :class="{ 'opacity-50': store.outOfFilter.has(n.id) }">
          <input
            v-if="canEdit"
            type="checkbox"
            class="mt-1.5"
            :checked="selected.includes(n.id)"
            :disabled="bulkRunning"
            :aria-label="t('triage.select', { title: n.title })"
            data-test="select"
            @change="toggle(n.id, ($event.target as HTMLInputElement).checked)"
          />
          <NewsItem :item="n" class="min-w-0 flex-1" />
          <button
            v-if="canEdit"
            type="button"
            class="btn"
            :aria-expanded="triaging === n.id"
            :disabled="bulkRunning"
            data-test="triage"
            @click="triaging = triaging === n.id ? null : n.id"
          >
            {{ t("triage.open") }}
          </button>
        </div>
        <TriagePanel v-if="triaging === n.id" :item="n" @done="triaging = null" @cancel="triaging = null" />
      </li>
    </ul>
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500">{{ t("news.none") }}</p>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button
      v-if="store.hasMore"
      type="button"
      class="btn"
      data-test="more"
      :disabled="more.busy.value || load.busy.value"
      @click="more.run(store.more)"
    >
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
