<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SearchHit, SearchQuery } from "@/api/types";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import Badge from "@/components/content/Badge.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { ANALYSIS_STATUSES, NEWS_STATUSES, RELEVANCES, SEARCH_KINDS } from "@/content/enums";
import { recordPath } from "@/content/links";
import { formatDate } from "@/format";
import { snippetHtml } from "@/markdown/render";
import { useSearchStore } from "@/stores/search";
import { useTopicsStore } from "@/stores/topics";

const FILTERS = ["q", "kind", "topic", "status", "tag", "relevance"] as const;

const { t, locale } = useI18n();
const store = useSearchStore();
const topics = useTopicsStore();
const { filters, apply, onFilters } = useQueryFilters(FILTERS);
const { topicOptions, tagOptions, enumOptions } = useFilterOptions();
const load = useAction();
const more = useAction();

/** Analysis statuses match analyses only, news statuses news only. */
const statusOptions = computed(() => [
  ...enumOptions(ANALYSIS_STATUSES.slice(0, 3), "analysisStatus"),
  ...enumOptions(NEWS_STATUSES, "newsStatus"),
]);
const fields = computed<FilterField[]>(() => [
  { key: "q", label: t("filters.q") },
  { key: "kind", label: t("filters.kind"), options: enumOptions(SEARCH_KINDS, "searchKind") },
  { key: "topic", label: t("filters.topic"), options: topicOptions.value },
  { key: "status", label: t("filters.status"), options: statusOptions.value },
  { key: "tag", label: t("filters.tag"), options: tagOptions.value },
  { key: "relevance", label: t("filters.minRelevance"), options: enumOptions(RELEVANCES, "relevance") },
]);

const hasQuery = computed(() => !!filters.value.q);

function hitLabel(hit: SearchHit): string {
  return hit.kind === "overview" && hit.topic ? `${topics.title(hit.topic)} / ${hit.title}` : hit.title;
}

onFilters((f) => {
  if (f.q) void load.run(() => store.load(f as SearchQuery));
});
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.search") }}</h1>
      <span v-if="hasQuery" class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="!hasQuery" class="text-slate-500" data-test="prompt">{{ t("search.prompt") }}</p>
    <template v-else>
      <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
      <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800">
        <li v-for="hit in store.items" :key="`${hit.kind}:${hit.key}`" class="space-y-1 py-3" data-test="hit">
          <div class="flex flex-wrap items-baseline gap-2">
            <Badge>{{ t(`searchKind.${hit.kind}`) }}</Badge>
            <RouterLink :to="recordPath(hit.kind, hit.key)" class="font-medium hover:underline">{{ hitLabel(hit) }}</RouterLink>
            <span class="text-xs text-slate-500">{{ formatDate(hit.updated_at, locale) }}</span>
          </div>
          <!-- eslint-disable-next-line vue/no-v-html -- snippetHtml escapes everything but the match marks -->
          <p class="text-sm text-slate-600 dark:text-slate-400" data-test="snippet" v-html="snippetHtml(hit.snippet)"></p>
        </li>
      </ul>
      <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500">{{ t("search.none") }}</p>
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
    </template>
  </section>
</template>
