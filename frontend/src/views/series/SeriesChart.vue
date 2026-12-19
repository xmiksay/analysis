<script setup lang="ts">
import { computed, ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import RenderedBlock from "@/components/content/RenderedBlock.vue";
import { BUCKETS, chartSource, PERIODS, type ChartBucket, type Period } from "@/content/series";

/** A series' chart (the server's chart block) with its period and bucket pickers; `revision`: draw it again. */
const props = defineProps<{ slug: string; revision?: number }>();
const { t } = useI18n();
const id = useId();
const period = ref<Period>("-1y");
const bucket = ref<ChartBucket>("auto");

/** Message keys cannot start with `-`. */
const periodKey = (p: Period) => (p === "all" ? p : `last${p.slice(1)}`);

const source = computed(() => chartSource([props.slug], { period: period.value, bucket: bucket.value }));
</script>

<template>
  <section class="space-y-3" data-test="series-chart" :aria-labelledby="`${id}-h`">
    <div class="flex flex-wrap items-end gap-3 text-sm">
      <h2 :id="`${id}-h`" class="mr-auto text-lg font-semibold">{{ t("series.chart") }}</h2>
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
