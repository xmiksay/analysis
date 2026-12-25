<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ChangeUnit, SeriesPolarity } from "@/api/types";
import { ARROWS, changeTone, formatChange } from "@/content/markets";

/**
 * A change with its arrow (the direction is never told by color alone); a dash for none. Its color is whether the
 * move is favorable from the space's viewpoint (`polarity`): green good, red bad, neutral muted; good and bad are
 * also said in words (`title`, screen-reader text).
 */
const props = withDefaults(defineProps<{ value?: number | null; unit: ChangeUnit; polarity?: SeriesPolarity }>(), { value: null, polarity: "neutral" });
const { t, locale } = useI18n();
const change = computed(() => formatChange(props.value, props.unit, locale.value, t("markets.pp")));
const tone = computed(() => (change.value ? changeTone(change.value.dir, props.polarity) : "neutral"));
/** Good or bad in words too (a tooltip, and for screen readers), never by color alone; none for neutral. */
const toneLabel = computed(() => (tone.value === "neutral" ? undefined : t(`markets.tones.${tone.value}`)));
const TONES = { good: "text-green-700 dark:text-green-400", bad: "text-red-700 dark:text-red-400", neutral: "text-slate-600 dark:text-slate-400" } as const;
</script>

<template>
  <span v-if="change" class="whitespace-nowrap tabular-nums" :class="TONES[tone]" :title="toneLabel" :data-dir="change.dir" :data-tone="tone" data-test="change">
    <span aria-hidden="true">{{ ARROWS[change.dir] }}</span> {{ change.text }}<span v-if="toneLabel" class="sr-only" data-test="tone">, {{ toneLabel }}</span>
  </span>
  <span v-else class="text-slate-400" data-test="change">–</span>
</template>
