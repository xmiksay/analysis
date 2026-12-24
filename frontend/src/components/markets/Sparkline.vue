<script setup lang="ts">
import { computed } from "vue";
import { sparkPath } from "@/content/markets";

/** A small line of `values` (oldest left), labelled for assistive technology; nothing under two values. */
const props = withDefaults(defineProps<{ values: readonly number[]; label: string; width?: number; height?: number }>(), { width: 96, height: 24 });
const path = computed(() => sparkPath(props.values, props.width, props.height));
</script>

<template>
  <svg
    v-if="path"
    :width="width"
    :height="height"
    :viewBox="`0 0 ${width} ${height}`"
    role="img"
    :aria-label="label"
    class="inline-block text-slate-600 dark:text-slate-300"
    data-test="spark"
  >
    <path :d="path" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
  </svg>
  <span v-else class="text-slate-400" data-test="no-spark">–</span>
</template>
