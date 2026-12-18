<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AnalysesQuery } from "@/api/types";
import AnalysisItem from "@/components/content/AnalysisItem.vue";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { ANALYSIS_STATUSES, IMPACTS, RELEVANCES } from "@/content/enums";
import { formatDay, groupByDay } from "@/format";
import { useAnalysesStore } from "@/stores/analyses";
import { useContextStore } from "@/stores/context";

const FILTERS = ["topic", "status", "tag", "relevance", "impact", "q"] as const;

const { t, locale } = useI18n();
const store = useAnalysesStore();
const context = useContextStore();
const { filters, apply, onFilters } = useQueryFilters(FILTERS);
const { topicOptions, tagOptions, enumOptions } = useFilterOptions();
const load = useAction();
const more = useAction();

const fields = computed<FilterField[]>(() => [
  { key: "q", label: t("filters.q") },
  { key: "topic", label: t("filters.topic"), options: topicOptions.value },
  { key: "status", label: t("filters.status"), options: enumOptions(ANALYSIS_STATUSES, "analysisStatus") },
  { key: "tag", label: t("filters.tag"), options: tagOptions.value },
  { key: "relevance", label: t("filters.minRelevance"), options: enumOptions(RELEVANCES, "relevance") },
  { key: "impact", label: t("filters.impact"), options: enumOptions(IMPACTS, "impact") },
]);

/** The timeline: analyses by the day they were last updated (the list is newest first). */
const days = computed(() => groupByDay(store.items, (a) => a.updated_at));

onFilters((f) => void load.run(() => store.load(f as AnalysesQuery)));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.analyses") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
      <RouterLink
        v-if="context.can('editor')"
        :to="{ path: '/new/analysis', query: filters.topic ? { topic: filters.topic } : {} }"
        class="btn ml-auto"
        data-test="new-analysis"
      >
        {{ t("analyses.new") }}
      </RouterLink>
    </header>
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ol v-else class="space-y-6" data-test="timeline">
      <li v-for="d in days" :key="d.day" class="space-y-3" :data-test="`day-${d.day}`">
        <h2 class="sticky top-0 bg-slate-50 py-1 text-sm font-semibold text-slate-500 dark:bg-slate-950">
          {{ formatDay(d.items[0]!.updated_at, locale) }}
        </h2>
        <ul class="space-y-4 border-l-2 border-slate-200 pl-4 dark:border-slate-800">
          <li v-for="a in d.items" :key="a.slug"><AnalysisItem :item="a" /></li>
        </ul>
      </li>
    </ol>
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500">{{ t("analyses.none") }}</p>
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
