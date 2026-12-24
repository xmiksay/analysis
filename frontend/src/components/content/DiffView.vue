<script setup lang="ts">
import { computed } from "vue";
import { lineDiff } from "@/content/diff";

const props = defineProps<{ before: string; after: string }>();
const lines = computed(() => lineDiff(props.before, props.after));

const STYLE = {
  add: "bg-green-100 text-green-900 dark:bg-green-950 dark:text-green-200",
  del: "bg-red-100 text-red-900 dark:bg-red-950 dark:text-red-200",
  same: "",
};
const SIGN = { add: "+ ", del: "- ", same: "  " };
</script>

<template>
  <div class="overflow-x-auto rounded border border-slate-200 font-mono text-xs leading-5 dark:border-slate-800" data-test="diff">
    <div v-for="(l, i) in lines" :key="i" :class="STYLE[l.kind]" :data-kind="l.kind" class="px-2 whitespace-pre-wrap">
      <span class="text-slate-400 select-none">{{ SIGN[l.kind] }}</span>{{ l.text }}
    </div>
  </div>
</template>
