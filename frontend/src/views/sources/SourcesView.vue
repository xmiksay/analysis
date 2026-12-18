<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import type { SourcesQuery } from "@/api/types";
import Badge from "@/components/content/Badge.vue";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { TONES } from "@/content/enums";
import { useSourcesStore } from "@/stores/sources";
import { SOURCE_RELEVANCES } from "./model";

/** The stored source records ("load more", filtered by relevance); any domain opens by name, with its defaults. */
const { t } = useI18n();
const router = useRouter();
const store = useSourcesStore();
const { filters, apply, onFilters } = useQueryFilters(["relevance"] as const);
const { enumOptions } = useFilterOptions();
const load = useAction();
const more = useAction();
const domain = ref("");

const fields = computed<FilterField[]>(() => [
  { key: "relevance", label: t("sources.relevance"), options: enumOptions(SOURCE_RELEVANCES, "sourceRelevance") },
]);

function open() {
  const d = domain.value.trim().toLowerCase();
  if (d) void router.push({ name: "source", params: { domain: d } });
}

onFilters((f) => void load.run(() => store.load(f as SourcesQuery)));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.sources") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <p class="text-sm text-slate-500">{{ t("sources.intro") }}</p>
    <div class="flex flex-wrap items-end gap-6">
      <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
      <form class="flex items-end gap-2 text-sm" data-test="open-domain" @submit.prevent="open">
        <label class="flex flex-col gap-1">
          <span class="text-xs text-slate-500">{{ t("sources.domain") }}</span>
          <input v-model="domain" class="input" placeholder="example.com" data-test="domain" />
        </label>
        <button type="submit" class="btn">{{ t("sources.open") }}</button>
      </form>
    </div>
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800" data-test="source-list">
      <li v-for="s in store.items" :key="s.domain" class="flex flex-wrap items-baseline gap-x-3 gap-y-1 py-2 text-sm" :data-test="`source-${s.domain}`">
        <RouterLink :to="`/sources/${s.domain}`" class="font-medium hover:underline">{{ s.domain }}</RouterLink>
        <Badge :tone="TONES.sourceRelevance[s.relevance]">{{ t(`sourceRelevance.${s.relevance}`) }}</Badge>
        <Badge v-if="!s.fetch_articles">{{ t("sources.noFetch") }}</Badge>
        <Badge v-if="s.images === 'link'">{{ t("sources.imagesMode.link") }}</Badge>
        <span v-if="s.include.length || s.exclude.length" class="text-xs text-slate-500">
          {{ t("sources.selectorCount", { include: s.include.length, exclude: s.exclude.length }) }}
        </span>
        <RouterLink :to="{ path: '/news', query: { domain: s.domain } }" class="link ml-auto text-xs" data-test="source-news">
          {{ t("sources.news") }}
        </RouterLink>
      </li>
    </ul>
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500">{{ t("sources.none") }}</p>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="more.run(store.more)">
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
