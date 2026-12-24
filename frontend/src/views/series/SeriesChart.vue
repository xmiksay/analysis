<script setup lang="ts">
import { computed, ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import RenderedBlock from "@/components/content/RenderedBlock.vue";
import { BUCKETS, chartSource, lineStyle, PERIODS, type ChartBucket, type Period } from "@/content/series";

/**
 * A series' chart (the server's chart block) with its period and bucket pickers; `revision`: draw it again. A `%`
 * series is drawn as steps; one with OHLC data (`ohlc`) also as candles, with its volume as bars (`volume`).
 */
const props = withDefaults(defineProps<{ slug: string; unit?: string; ohlc?: boolean; volume?: boolean; revision?: number }>(), {
  unit: "",
  ohlc: false,
  volume: false,
  revision: 0,
});
const { t } = useI18n();
const id = useId();
const period = ref<Period>("-1y");
const bucket = ref<ChartBucket>("auto");
const candle = ref(false);

/** Message keys cannot start with `-`. */
const periodKey = (p: Period) => (p === "all" ? p : `last${p.slice(1)}`);

const source = computed(() => {
  const asCandles = props.ohlc && candle.value;
  return chartSource([props.slug], {
    period: period.value,
    bucket: bucket.value,
    style: asCandles ? "candle" : lineStyle(props.unit),
    bars: asCandles && props.volume ? [`${props.slug}.volume`] : [],
  });
});
</script>

<template>
  <section class="space-y-3" data-test="series-chart" :aria-labelledby="`${id}-h`">
    <div class="flex flex-wrap items-end gap-3 text-sm">
      <h2 :id="`${id}-h`" class="mr-auto text-lg font-semibold">{{ t("series.chart") }}</h2>
      <label v-if="ohlc" class="flex flex-col gap-1">
        <span class="text-xs text-slate-500">{{ t("series.style") }}</span>
        <select v-model="candle" class="input" data-test="style">
          <option :value="false">{{ t("series.styles.line") }}</option>
          <option :value="true">{{ t("series.styles.candle") }}</option>
        </select>
      </label>
      <label class="flex flex-col gap-1">
        <span class="text-xs text-slate-500">{{ t("series.period") }}</span>
        <select v-model="period" class="input" data-test="period">
          <option v-for="p in PERIODS" :key="p" :value="p">{{ t(`series.periods.${periodKey(p)}`) }}</option>
        </select>
      </label>
      <label class="flex flex-col gap-1">
        <span class="text-xs text-slate-500">{{ t("series.bucket") }}</span>
        <select v-model="bucket" class="input" data-test="bucket">
          <option v-for="b in BUCKETS" :key="b" :value="b">{{ t(`series.buckets.${b}`) }}</option>
        </select>
      </label>
    </div>
    <RenderedBlock kind="chart" :source="source" :revision="revision" />
  </section>
</template>
