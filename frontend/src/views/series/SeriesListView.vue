<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SeriesQuery } from "@/api/types";
import Badge from "@/components/content/Badge.vue";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import TopicLinks from "@/components/content/TopicLinks.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { formatPointTime, formatValue, seriesPath } from "@/content/series";
import { useContextStore } from "@/stores/context";
import { useSeriesStore } from "@/stores/series";

/** The space's time series by slug (filter: a topic with its subtopics), each with a pinned marker, its connector's kind, a failed sync and its last point. */
const { t, locale } = useI18n();
const store = useSeriesStore();
const context = useContextStore();
const { filters, apply, onFilters } = useQueryFilters(["topic"] as const);
const { topicOptions } = useFilterOptions();
const load = useAction();
const more = useAction();

const fields = computed<FilterField[]>(() => [{ key: "topic", label: t("filters.topic"), options: topicOptions.value }]);

onFilters((f) => void load.run(() => store.load(f as SeriesQuery)));
const loadMore = () => void more.run(store.more);
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.series") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
      <RouterLink to="/series/overview" class="link text-sm" data-test="overview">{{ t("markets.title") }}</RouterLink>
      <div v-if="context.can('editor')" class="ml-auto flex flex-wrap gap-2">
        <RouterLink to="/import/series" class="btn" data-test="import">{{ t("series.import") }}</RouterLink>
        <RouterLink to="/new/series" class="btn-primary" data-test="new">{{ t("series.new") }}</RouterLink>
      </div>
    </header>
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="load.message.value" class="error" data-test="error">{{ load.message.value }}</p>
    <p v-else-if="load.busy.value && !store.items.length" class="text-slate-500" data-test="loading">{{ t("common.loading") }}</p>
    <p v-else-if="!store.items.length" class="text-slate-500" data-test="none">{{ t("series.none") }}</p>
    <div v-else class="overflow-x-auto">
      <table class="w-full text-left text-sm" data-test="series-table">
        <thead class="text-slate-500">
          <tr>
            <th scope="col" class="py-2 pr-3">{{ t("series.name") }}</th>
            <th scope="col" class="pr-3">{{ t("series.unit") }}</th>
            <th scope="col" class="pr-3">{{ t("series.topics") }}</th>
            <th scope="col" class="pr-3 text-right">{{ t("series.pointCount") }}</th>
            <th scope="col">{{ t("series.last") }}</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
          <tr v-for="s in store.items" :key="s.slug" class="align-top" :data-test="`series-${s.slug}`">
            <td class="py-2 pr-3">
              <RouterLink :to="seriesPath(s.slug)" class="font-medium hover:underline" data-test="name">{{ s.name }}</RouterLink>
              <code class="block text-xs text-slate-500">{{ s.slug }}</code>
              <span v-if="s.connector || s.pinned" class="mt-1 flex flex-wrap gap-1">
                <Badge v-if="s.pinned" tone="blue" data-test="pinned">{{ t("markets.pinned") }}</Badge>
                <Badge v-if="s.connector" data-test="connector-kind" :title="t(`connector.kinds.${s.connector.kind}`)">{{ s.connector.kind }}</Badge>
                <Badge v-if="s.connector && s.sync?.error" tone="red" data-test="sync-failed" :title="s.sync.error">{{ t("connector.failed") }}</Badge>
              </span>
            </td>
            <td class="py-2 pr-3" data-test="unit">{{ s.unit }}</td>
            <td class="py-2 pr-3"><TopicLinks :slugs="s.topics" /></td>
            <td class="py-2 pr-3 text-right tabular-nums" data-test="count">{{ s.point_count.toLocaleString(locale) }}</td>
            <td class="py-2 tabular-nums" data-test="last">
              <template v-if="s.last">
                {{ formatValue(s.last.value, locale, s.unit) }}
                <span class="block text-xs text-slate-500">{{ formatPointTime(s.last.ts) }}</span>
              </template>
              <span v-else class="text-slate-500">–</span>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="loadMore">
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
