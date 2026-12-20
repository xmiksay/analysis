<script setup lang="ts">
import { useI18n } from "vue-i18n";

/** A reader route that answered 404: the space or record is not followed, not shared or gone. */
defineProps<{ message: string }>();
const { t } = useI18n();
</script>

<template>
  <section class="space-y-2" data-test="unavailable">
    <h1 class="text-2xl font-bold">{{ t("shared.unavailableTitle") }}</h1>
    <p class="text-slate-600 dark:text-slate-400">{{ message }}</p>
  </section>
</template>
