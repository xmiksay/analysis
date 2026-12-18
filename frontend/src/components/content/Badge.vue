<script setup lang="ts">
export type Tone = "slate" | "blue" | "green" | "amber" | "red";

withDefaults(defineProps<{ tone?: Tone }>(), { tone: "slate" });

const TONES: Record<Tone, string> = {
  slate: "bg-slate-100 text-slate-700 dark:bg-slate-800 dark:text-slate-300",
  blue: "bg-blue-100 text-blue-800 dark:bg-blue-950 dark:text-blue-200",
  green: "bg-green-100 text-green-800 dark:bg-green-950 dark:text-green-200",
  amber: "bg-amber-100 text-amber-800 dark:bg-amber-900 dark:text-amber-200",
  red: "bg-red-100 text-red-800 dark:bg-red-950 dark:text-red-200",
};
</script>

<template>
  <span class="inline-block rounded px-1.5 text-xs whitespace-nowrap" :class="TONES[tone]"><slot /></span>
</template>
