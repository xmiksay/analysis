<script setup lang="ts">
import { ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import { get } from "@/api/client";
import type { SeriesRef, SeriesSummary } from "@/api/types";
import RenderedBlock from "@/components/content/RenderedBlock.vue";
import { useAction } from "@/composables/useAction";
import { chartSource, formatPointTime, formatValue, lineStyle, seriesPath } from "@/content/series";
import { useContextStore } from "@/stores/context";
import { useSeriesStore } from "@/stores/series";
import { useTopicsStore } from "@/stores/topics";

/**
 * The series linked to a topic: each with its last point and a chart of the last year (steps for a `%` series).
 * Editors link a series (by slug, suggestions from the space's series) or unlink one (`PUT` / `DELETE
 * /api/series/{slug}/topics/{topic}`).
 */
const props = defineProps<{ topic: string; series: readonly SeriesRef[] }>();
const { t, locale } = useI18n();
const store = useSeriesStore();
const topics = useTopicsStore();
const context = useContextStore();
const id = useId();
const link = useAction();
const slug = ref("");
const options = ref<SeriesSummary[]>([]);

/** Suggestions for the link input: the first page of the space's series (a slug not among them still works). */
async function loadOptions() {
  if (options.value.length) return;
  options.value = (await get("/api/series", { query: { limit: 200 } })).items;
}

/** Links / unlinks this topic, then reloads the topic (its series list). */
async function setLinked(series: string, on: boolean) {
  await store.setTopic(series, props.topic, on);
  await topics.loadDetail(props.topic);
}

async function onLink() {
  const s = slug.value.trim();
  if (!s) return;
  if (await link.run(() => setLinked(s, true))) slug.value = "";
}
</script>

<template>
  <section class="space-y-3" data-test="topic-series" :aria-labelledby="`${id}-h`">
    <h2 :id="`${id}-h`" class="text-lg font-semibold">{{ t("series.title") }}</h2>
    <ul v-if="series.length" class="grid gap-4 md:grid-cols-2">
      <li v-for="s in series" :key="s.slug" class="space-y-2 rounded border border-slate-200 p-3 dark:border-slate-800" :data-test="`series-${s.slug}`">
        <div class="flex flex-wrap items-baseline gap-2">
          <RouterLink :to="seriesPath(s.slug)" class="font-medium hover:underline">{{ s.name }}</RouterLink>
          <span v-if="s.last" class="tabular-nums" data-test="last">
            {{ formatValue(s.last.value, locale, s.unit) }}
            <span class="text-xs text-slate-500">{{ formatPointTime(s.last.ts) }}</span>
          </span>
          <button
            v-if="context.can('editor')"
            type="button"
            class="btn ml-auto px-2 py-0.5 text-xs"
            :disabled="link.busy.value"
            data-test="unlink"
            @click="link.run(() => setLinked(s.slug, false))"
          >
            {{ t("series.unlink") }}
          </button>
        </div>
        <RenderedBlock kind="chart" :source="chartSource([s.slug], { period: '-1y', style: lineStyle(s.unit) })" />
      </li>
    </ul>
    <p v-else class="text-sm text-slate-500">{{ t("series.noneLinked") }}</p>
    <form v-if="context.can('editor')" class="flex flex-wrap items-end gap-2 text-sm" data-test="link-series" @submit.prevent="onLink">
      <label class="flex flex-col gap-1">
        <span class="text-xs text-slate-500">{{ t("series.linkLabel") }}</span>
        <input v-model="slug" class="input font-mono" :list="`${id}-options`" data-test="link-slug" @focus="loadOptions().catch(() => undefined)" />
        <datalist :id="`${id}-options`">
          <option v-for="o in options" :key="o.slug" :value="o.slug">{{ o.name }}</option>
        </datalist>
      </label>
      <button type="submit" class="btn" :disabled="link.busy.value || !slug.trim()" data-test="link">{{ t("series.link") }}</button>
      <p v-if="link.message.value" class="error w-full" role="alert">{{ link.message.value }}</p>
    </form>
  </section>
</template>
