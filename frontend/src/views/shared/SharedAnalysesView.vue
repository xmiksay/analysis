<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import Badge from "@/components/content/Badge.vue";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { TONES } from "@/content/enums";
import { sharedTopicRows } from "@/content/tree";
import { formatDate } from "@/format";
import { useSharedAnalysesStore, useSharedStore } from "@/stores/shared";

const FILTERS = ["topic", "q"] as const;

/** A followed space's analyses (active and superseded), newest update first; filters: topic, text. */
const props = defineProps<{ space: string }>();
const { t, locale } = useI18n();
const shared = useSharedStore();
const store = useSharedAnalysesStore();
const { filters, apply, onFilters } = useQueryFilters(FILTERS);
const load = useAction();
const more = useAction();

const space = computed(() => props.space.toLowerCase());
const fields = computed<FilterField[]>(() => [
  {
    key: "topic",
    label: t("filters.topic"),
    options: sharedTopicRows(shared.tree?.items ?? []).map((r) => ({ value: r.topic.slug, label: `${"  ".repeat(r.depth)}${r.topic.title}` })),
  },
  { key: "q", label: t("filters.q") },
]);

onFilters((f) => void load.run(() => store.load({ ...f, space: space.value })));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("shared.analyses") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800">
      <li v-for="a in store.items" :key="a.slug" class="space-y-1 py-3" :data-test="`analysis-${a.slug}`">
        <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
          <RouterLink :to="`/@${space}/analyses/${a.slug}`" class="font-medium hover:underline">{{ a.title }}</RouterLink>
          <Badge v-if="a.status !== 'active'" :tone="TONES.analysisStatus[a.status]">{{ t(`analysisStatus.${a.status}`) }}</Badge>
          <Badge :tone="TONES.relevance[a.relevance]">{{ t(`relevance.${a.relevance}`) }}</Badge>
          <Badge :tone="TONES.impact[a.impact]">{{ t(`impact.${a.impact}`) }}</Badge>
        </div>
        <div class="text-xs text-slate-500">{{ formatDate(a.updated_at, locale) }}</div>
        <Markdown v-if="a.summary" :source="a.summary" :shared="space" :cross-links="a.cross_links" class="prose-sm" />
      </li>
    </ul>
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500">{{ t("analyses.none") }}</p>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="more.run(store.more)">
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
