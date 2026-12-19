<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { ShareWarning } from "@/api/types";

/** What a snapshot left out (images shown as their alt text), in words. */
defineProps<{ warnings: readonly ShareWarning[] }>();
const { t } = useI18n();
</script>

<template>
  <div
    v-if="warnings.length"
    role="status"
    class="space-y-1 rounded border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900 dark:border-amber-800 dark:bg-amber-950 dark:text-amber-200"
    data-test="share-warnings"
  >
    <p class="font-medium">{{ t("shares.warningsTitle", { n: warnings.length }) }}</p>
    <ul class="max-h-40 list-disc overflow-y-auto pl-5">
      <li v-for="(w, i) in warnings" :key="i" class="break-all" data-test="share-warning">{{ t(`shares.warnings.${w.code}`, { value: w.value }) }}</li>
    </ul>
  </div>
</template>
