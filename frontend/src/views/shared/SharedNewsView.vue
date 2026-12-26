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
import { useSharedNewsStore, useSharedStore } from "@/stores/shared";
import SharedUnavailable from "./SharedUnavailable.vue";

const FILTERS = ["topic", "q"] as const;

/** A followed space's triaged news (phase 15): metadata + the original link, newest published first. */
const props = defineProps<{ space: string }>();
const { t, locale } = useI18n();
const shared = useSharedStore();
const store = useSharedNewsStore();
const { filters, apply, onFilters } = useQueryFilters(FILTERS);
const load = useAction();
const more = useAction();

const space = computed(() => props.space.toLowerCase());
/** Not followed, or the publisher does not share its news. */
const unavailable = computed(() => load.error.value?.status === 404);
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
  <SharedUnavailable v-if="unavailable" :message="t('shared.newsUnavailable')" />
  <section v-else class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("shared.news") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800">
      <li v-for="n in store.items" :key="n.id" class="space-y-1 py-3" :data-test="`news-${n.id}`">
        <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
          <a :href="n.url" target="_blank" rel="noopener noreferrer nofollow" class="font-medium break-words hover:underline" data-test="title">
            {{ n.title || n.url }}
          </a>
          <Badge :tone="TONES.newsStatus[n.status]">{{ t(`newsStatus.${n.status}`) }}</Badge>
        </div>
        <div class="flex flex-wrap gap-x-3 text-xs text-slate-500">
          <span data-test="domain">{{ n.domain }}</span>
          <span>{{ formatDate(n.published_at ?? n.created_at, locale) }}</span>
        </div>
        <Markdown v-if="n.summary" :source="n.summary" :shared="space" :cross-links="n.cross_links" class="prose-sm line-clamp-4" />
        <ul v-if="n.topics.length" class="flex flex-wrap gap-x-2 text-sm" data-test="topics">
          <li v-for="tp in n.topics" :key="tp.slug">
            <RouterLink :to="`/@${space}/topics/${tp.slug}`" class="link">{{ tp.title }}</RouterLink>
          </li>
        </ul>
        <ul v-if="n.analyses.length" class="flex flex-wrap gap-x-2 text-sm" data-test="analyses">
          <li class="text-slate-500">{{ t("shared.newsAnalyses") }}</li>
          <li v-for="a in n.analyses" :key="a.slug">
            <RouterLink :to="`/@${space}/analyses/${a.slug}`" class="link">{{ a.title }}</RouterLink>
          </li>
        </ul>
      </li>
    </ul>
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500" data-test="none">{{ t("news.none") }}</p>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="more.run(store.more)">
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
