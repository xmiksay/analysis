<script setup lang="ts">
import { computed, useId, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { formatPointTime, formatValue } from "@/content/series";
import { useSeriesStore } from "@/stores/series";

/** The open series' points, newest first, a page at a time ("older points"); reloaded after each write. */
const props = defineProps<{ slug: string; unit: string; revision?: number }>();
const { t, locale } = useI18n();
const store = useSeriesStore();
const id = useId();
const load = useAction();
const more = useAction();

const rows = computed(() => (store.points?.slug === props.slug ? store.points : null));

watch([() => props.slug, () => props.revision], ([slug]) => void load.run(() => store.loadPoints(slug)), { immediate: true });
</script>

<template>
  <section class="space-y-3" data-test="points" :aria-labelledby="`${id}-h`">
    <h2 :id="`${id}-h`" class="text-lg font-semibold">{{ t("series.points") }}</h2>
    <p v-if="load.message.value" class="error">{{ load.message.value }}</p>
    <p v-else-if="!rows && load.busy.value" class="text-sm text-slate-500">{{ t("common.loading") }}</p>
    <p v-else-if="rows && !rows.items.length" class="text-sm text-slate-500" data-test="no-points">{{ t("series.noPoints") }}</p>
    <table v-else-if="rows" class="text-left text-sm" data-test="points-table">
      <thead class="text-slate-500">
        <tr>
          <th scope="col" class="py-1 pr-6">{{ t("series.time") }}</th>
          <th scope="col" class="py-1 text-right">{{ t("series.value") }}</th>
        </tr>
      </thead>
      <tbody class="divide-y divide-slate-200 tabular-nums dark:divide-slate-800">
        <tr v-for="p in rows.items" :key="p.ts" data-test="point">
          <td class="py-1 pr-6">{{ formatPointTime(p.ts) }}</td>
          <td class="py-1 text-right">{{ formatValue(p.value, locale, unit) }}</td>
        </tr>
      </tbody>
    </table>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button
      v-if="rows?.more"
      type="button"
      class="btn"
      data-test="older"
      :disabled="more.busy.value || load.busy.value"
      @click="more.run(() => store.loadPoints(slug, true))"
    >
      {{ t("series.older") }}
    </button>
  </section>
</template>
