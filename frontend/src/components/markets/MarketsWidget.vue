<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { formatValue, seriesPath } from "@/content/series";
import { useContextStore } from "@/stores/context";
import { useMarketsStore } from "@/stores/markets";
import Change from "./Change.vue";
import Sparkline from "./Sparkline.vue";

/**
 * The dashboard's markets: the pinned series with their last value, 1d / 1m change and a sparkline. Without pinned
 * series it is hidden from viewers; editors get a hint how to pin one. A failed read shows its error. `compact` (the
 * Today view): the last value and the 1d change only.
 */
const props = defineProps<{ compact?: boolean }>();
const { t, locale } = useI18n();
const store = useMarketsStore();
const context = useContextStore();
const load = useAction();

// Compact shows no sparkline: none is fetched.
onMounted(() => void load.run(() => store.loadPinned(!props.compact)));
</script>

<template>
  <section v-if="load.message.value" class="space-y-3" data-test="markets-widget">
    <h2 class="text-lg font-semibold">{{ t("markets.widget") }}</h2>
    <p class="error" data-test="markets-error">{{ load.message.value }}</p>
  </section>
  <section v-else-if="store.pinned?.rows.length" class="space-y-3" data-test="markets-widget">
    <h2 class="text-lg font-semibold">{{ t("markets.widget") }}</h2>
    <ul class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="r in store.pinned.rows" :key="r.series" class="flex flex-wrap items-center gap-x-3 gap-y-1 py-2" :data-test="`pinned-${r.series}`">
        <RouterLink :to="seriesPath(r.series)" class="min-w-32 flex-1 font-medium hover:underline">{{ r.name }}</RouterLink>
        <span class="tabular-nums" data-test="last">{{ r.last ? formatValue(r.last.value, locale, r.unit) : "–" }}</span>
        <span class="text-xs text-slate-500">{{ t("markets.columns.d1") }}</span>
        <Change :value="r.change_1d" :unit="r.change_unit" :polarity="r.polarity" />
        <template v-if="!compact">
          <span class="text-xs text-slate-500">{{ t("markets.columns.m1") }}</span>
          <Change :value="r.change_1m" :unit="r.change_unit" :polarity="r.polarity" />
          <Sparkline :values="r.spark ?? []" :label="t('markets.sparkLabel', { name: r.name, n: r.spark?.length ?? 0 })" :width="72" :height="20" />
        </template>
      </li>
    </ul>
    <RouterLink to="/markets" class="link text-sm" data-test="overview-link">{{ t("markets.fullOverview") }}</RouterLink>
  </section>
  <p v-else-if="store.pinned && context.can('editor')" class="text-sm text-slate-500" data-test="pin-hint">{{ t("markets.pinHint") }}</p>
</template>
