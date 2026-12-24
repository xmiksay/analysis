<script setup lang="ts">
import { computed, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import LoadState from "@/components/content/LoadState.vue";
import MarketsTable from "@/components/markets/MarketsTable.vue";
import { useAction } from "@/composables/useAction";
import { topicPath } from "@/content/links";
import { groupRows } from "@/content/markets";
import { formatDate } from "@/format";
import { useMarketsStore } from "@/stores/markets";
import { useTopicsStore } from "@/stores/topics";

/** The markets overview: every series' snapshot grouped along the topic tree, with sparklines. */
const { t, locale } = useI18n();
const store = useMarketsStore();
const topics = useTopicsStore();
const load = useAction();

const groups = computed(() => (store.overview ? groupRows(store.overview.rows, topics.tree) : []));

onMounted(() => void load.run(() => Promise.all([store.loadOverview(), topics.load()])));
</script>

<template>
  <LoadState :action="load" :ready="!!store.overview">
    <section v-if="store.overview" class="space-y-6" data-test="markets">
      <header class="flex flex-wrap items-baseline gap-3">
        <h1 class="text-2xl font-bold">{{ t("markets.title") }}</h1>
        <span class="text-sm text-slate-500" data-test="as-of">{{ t("markets.asOf", { at: formatDate(store.overview.as_of, locale) }) }}</span>
        <RouterLink to="/series" class="link ml-auto text-sm">{{ t("markets.allSeries") }}</RouterLink>
      </header>
      <p v-if="!groups.length" class="text-slate-500" data-test="none">{{ t("markets.none") }}</p>
      <section
        v-for="g in groups"
        :key="g.topic?.slug ?? ''"
        class="space-y-2"
        :class="{ 'border-l border-slate-200 pl-4 dark:border-slate-800': g.path.length > 1 }"
        :data-test="`group-${g.topic?.slug ?? 'other'}`"
      >
        <component :is="g.path.length > 1 ? 'h3' : 'h2'" class="font-semibold" :class="g.path.length > 1 ? 'text-base' : 'text-lg'" data-test="heading">
          <template v-if="g.topic">
            <template v-for="(tp, i) in g.path" :key="tp.slug">
              <span v-if="i" class="px-1 text-slate-400" aria-hidden="true">›</span>
              <RouterLink :to="topicPath(tp.slug)" class="hover:underline">{{ tp.title }}</RouterLink>
            </template>
          </template>
          <template v-else>{{ t("markets.other") }}</template>
        </component>
        <MarketsTable v-if="g.rows.length" :rows="g.rows" />
      </section>
      <p v-if="store.overview.truncated" class="text-sm text-slate-500" data-test="truncated">
        {{ t("markets.truncated", { n: store.overview.total - store.overview.rows.length, total: store.overview.total }) }}
      </p>
    </section>
  </LoadState>
</template>
