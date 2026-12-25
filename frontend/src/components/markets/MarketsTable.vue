<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { SeriesSnapshotRow } from "@/api/types";
import { topicPath } from "@/content/links";
import { columnClass, COLUMNS, formatChange, NARROW_SPARK } from "@/content/markets";
import { formatPointTime, formatValue, seriesPath } from "@/content/series";
import Change from "./Change.vue";
import Sparkline from "./Sparkline.vue";

/**
 * One group of the markets overview: a row per series with its snapshot; the less important columns hide on narrow
 * screens (`COLUMNS`), and whatever still does not fit scrolls inside the table's own box, never the page.
 * `plain`: names and topics as text, not links (another space's frozen table: its series are not readable here).
 */
defineProps<{ rows: readonly SeriesSnapshotRow[]; plain?: boolean }>();
const { t, locale } = useI18n();

const value = (v: number, unit = "") => formatValue(v, locale.value, unit);
const num = (v: number) => v.toLocaleString(locale.value, { maximumFractionDigits: 2 });
const gap = (v: number) => formatChange(v, "pct", locale.value, t("markets.pp"))?.text;
</script>

<template>
  <!-- `relative`: the cells' `sr-only` text (absolutely positioned) stays in the box instead of widening the page. -->
  <div class="relative overflow-x-auto">
  <table class="w-full text-left text-sm" data-test="markets-table">
    <thead class="text-xs text-slate-500">
      <tr>
        <th v-for="c in COLUMNS" :key="c.key" scope="col" class="py-1 pr-3 font-medium" :class="columnClass(c.key)" :data-col="c.key">
          {{ t(`markets.columns.${c.key}`) }}
        </th>
      </tr>
    </thead>
    <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
      <tr v-for="r in rows" :key="r.series" class="align-top" :data-test="`row-${r.series}`">
        <td class="py-2 pr-3">
          <span v-if="plain" class="font-medium" data-test="name">{{ r.name }}</span>
          <RouterLink v-else :to="seriesPath(r.series)" class="font-medium hover:underline" data-test="name">{{ r.name }}</RouterLink>
        </td>
        <td class="py-2 pr-3" :class="columnClass('topic')">
          <template v-for="(tp, i) in r.topics" :key="tp.slug">
            <template v-if="i">, </template>
            <template v-if="plain">{{ tp.title }}</template>
            <RouterLink v-else :to="topicPath(tp.slug)" class="hover:underline">{{ tp.title }}</RouterLink>
          </template>
        </td>
        <td class="py-2 pr-3 tabular-nums" data-test="last">
          <template v-if="r.last">
            {{ value(r.last.value, r.unit) }}
            <span class="block text-xs text-slate-500">{{ formatPointTime(r.last.ts) }}</span>
            <span v-if="r.last_change" class="block text-xs text-slate-500" data-test="last-change">
              {{ t("markets.changedOn", { date: formatPointTime(r.last_change) }) }}
            </span>
          </template>
          <span v-else class="text-slate-400">–</span>
        </td>
        <td class="py-2 pr-3" data-test="d1"><Change :value="r.change_1d" :unit="r.change_unit" :polarity="r.polarity" /></td>
        <td class="w-[60px] py-2 pr-3" :class="columnClass('sparkNarrow')" data-test="spark-narrow-cell">
          <Sparkline :values="r.spark ?? []" :label="t('markets.sparkLabel', { name: r.name, n: r.spark?.length ?? 0 })" v-bind="NARROW_SPARK" />
        </td>
        <td class="py-2 pr-3" :class="columnClass('m1')" data-test="m1"><Change :value="r.change_1m" :unit="r.change_unit" :polarity="r.polarity" /></td>
        <td class="py-2 pr-3" :class="columnClass('y1')" data-test="y1"><Change :value="r.change_1y" :unit="r.change_unit" :polarity="r.polarity" /></td>
        <td class="py-2 pr-3" :class="columnClass('y5')" data-test="y5"><Change :value="r.change_5y" :unit="r.change_unit" :polarity="r.polarity" /></td>
        <td class="py-2 pr-3 whitespace-nowrap tabular-nums" :class="columnClass('range')" data-test="range">
          <template v-if="r.min_52w && r.max_52w">{{ num(r.min_52w.value) }} – {{ num(r.max_52w.value) }}</template>
          <span v-else class="text-slate-400">–</span>
        </td>
        <td class="py-2 pr-3 tabular-nums" :class="columnClass('volume')" data-test="volume">
          <template v-if="r.volume_ratio != null">{{ num(r.volume_ratio) }}×</template>
          <span v-else class="text-slate-400">–</span>
        </td>
        <td class="py-2 pr-3 tabular-nums" :class="columnClass('gap')" data-test="gap">
          <template v-if="r.max_gap_pct != null && r.max_gap_at">
            {{ gap(r.max_gap_pct) }}
            <span class="block text-xs text-slate-500">{{ formatPointTime(r.max_gap_at) }}</span>
          </template>
          <span v-else class="text-slate-400">–</span>
        </td>
        <td class="py-2" :class="columnClass('spark')" data-test="spark-cell">
          <Sparkline :values="r.spark ?? []" :label="t('markets.sparkLabel', { name: r.name, n: r.spark?.length ?? 0 })" />
        </td>
      </tr>
    </tbody>
  </table>
  </div>
</template>
