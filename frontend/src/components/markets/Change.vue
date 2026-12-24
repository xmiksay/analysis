<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ChangeUnit } from "@/api/types";
import { ARROWS, formatChange } from "@/content/markets";

/** A change with its arrow (the direction is never told by color alone); a dash for none. */
const props = defineProps<{ value?: number | null; unit: ChangeUnit }>();
const { t, locale } = useI18n();
const change = computed(() => formatChange(props.value, props.unit, locale.value, t("markets.pp")));
const TONES = { up: "text-green-700 dark:text-green-400", down: "text-red-700 dark:text-red-400", flat: "text-slate-500" } as const;
</script>

<template>
  <span v-if="change" class="whitespace-nowrap tabular-nums" :class="TONES[change.dir]" :data-dir="change.dir" data-test="change">
    <span aria-hidden="true">{{ ARROWS[change.dir] }}</span> {{ change.text }}
  </span>
  <span v-else class="text-slate-400" data-test="change">–</span>
</template>
