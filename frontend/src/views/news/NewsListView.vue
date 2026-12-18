<script setup lang="ts">
import { computed, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import NewsItem from "@/components/content/NewsItem.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { NEWS_SORTS, NEWS_STATUSES } from "@/content/enums";
import { useFeedsStore } from "@/stores/feeds";
import { useNewsStore } from "@/stores/news";
import { NEWS_FILTERS, newsQuery } from "./filters";

const { t } = useI18n();
const store = useNewsStore();
const feeds = useFeedsStore();
const { filters, apply, onFilters } = useQueryFilters(NEWS_FILTERS);
const { topicOptions, tagOptions, enumOptions } = useFilterOptions();
const load = useAction();
const more = useAction();

const fields = computed<FilterField[]>(() => [
  { key: "q", label: t("filters.q") },
  { key: "status", label: t("filters.status"), options: enumOptions(NEWS_STATUSES, "newsStatus") },
  { key: "topic", label: t("filters.topic"), options: topicOptions.value },
  { key: "tag", label: t("filters.tag"), options: tagOptions.value },
  { key: "feed", label: t("filters.feed"), options: feeds.feeds.map((f) => ({ value: f.id, label: feeds.label(f) })) },
  { key: "domain", label: t("filters.domain") },
  { key: "sort", label: t("filters.sort"), options: enumOptions(NEWS_SORTS, "newsSort"), required: true },
]);

onFilters((f) => void load.run(() => store.load(newsQuery(f))));
onMounted(() => feeds.load().catch(() => undefined));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.news") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <!-- Part B adds triage actions next to the filters. -->
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800">
      <li v-for="n in store.items" :key="n.id" class="py-3"><NewsItem :item="n" /></li>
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
