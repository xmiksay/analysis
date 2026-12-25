<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { NARROW_SPARK } from "@/content/markets";
import { formatValue, seriesPath } from "@/content/series";
import { useContextStore } from "@/stores/context";
import { useMarketsStore } from "@/stores/markets";
import Change from "./Change.vue";
import Sparkline from "./Sparkline.vue";

/**
 * The dashboard's markets: the pinned series with their last value, 1d / 1m change and a sparkline. Without pinned
 * series it is hidden from viewers; editors get a hint how to pin one. A failed read shows its error. A row is one
 * line at any width: a phone shows name (truncated), last, 1d and the narrow sparkline; 1m joins from `sm` unless
 * `compact` (the Today view), which never shows it.
 */
defineProps<{ compact?: boolean }>();
const { t, locale } = useI18n();
const store = useMarketsStore();
const context = useContextStore();
const load = useAction();

onMounted(() => void load.run(() => store.loadPinned()));
</script>

<template>
  <section v-if="load.message.value" class="min-w-0 space-y-3" data-test="markets-widget">
    <h2 class="text-lg font-semibold">{{ t("markets.widget") }}</h2>
    <p class="error" data-test="markets-error">{{ load.message.value }}</p>
  </section>
  <!-- `min-w-0`: a grid item (the dashboard) is otherwise as wide as its rows untruncated, wider than a phone. -->
  <section v-else-if="store.pinned?.rows.length" class="min-w-0 space-y-3" data-test="markets-widget">
    <h2 class="text-lg font-semibold">{{ t("markets.widget") }}</h2>
    <ul class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="r in store.pinned.rows" :key="r.series" class="flex items-center gap-x-2 py-2 sm:gap-x-3" :data-test="`pinned-${r.series}`">
        <!-- `min-w-0` lets the name shrink below its text (an ellipsis) instead of pushing the row wider than a phone. -->
        <RouterLink :to="seriesPath(r.series)" :title="r.name" class="min-w-0 flex-1 truncate font-medium hover:underline" data-test="name">{{ r.name }}</RouterLink>
        <span class="whitespace-nowrap tabular-nums" data-test="last">{{ r.last ? formatValue(r.last.value, locale, r.unit) : "–" }}</span>
        <span class="text-xs text-slate-500">{{ t("markets.columns.d1") }}</span>
        <Change :value="r.change_1d" :unit="r.change_unit" :polarity="r.polarity" />
        <span v-if="!compact" class="hidden items-center gap-x-3 sm:flex" data-test="m1">
          <span class="text-xs text-slate-500">{{ t("markets.columns.m1") }}</span>
          <Change :value="r.change_1m" :unit="r.change_unit" :polarity="r.polarity" />
        </span>
        <Sparkline class="shrink-0" :values="r.spark ?? []" :label="t('markets.sparkLabel', { name: r.name, n: r.spark?.length ?? 0 })" v-bind="NARROW_SPARK" />
      </li>
    </ul>
    <RouterLink to="/markets" class="link text-sm" data-test="overview-link">{{ t("markets.fullOverview") }}</RouterLink>
  </section>
  <p v-else-if="store.pinned && context.can('editor')" class="text-sm text-slate-500" data-test="pin-hint">{{ t("markets.pinHint") }}</p>
</template>
