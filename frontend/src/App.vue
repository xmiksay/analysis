<script setup lang="ts">
import { useI18n } from "vue-i18n";
import AppHeader from "@/components/AppHeader.vue";
import { useContextStore } from "@/stores/context";
import NoAccessView from "@/views/space/NoAccessView.vue";

const { t } = useI18n();
const context = useContextStore();
</script>

<template>
  <div class="min-h-screen bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
    <AppHeader />
    <main class="mx-auto max-w-5xl px-4 py-8">
      <p v-if="context.failed" data-test="boot-error" class="error">{{ t("errors.boot") }}</p>
      <NoAccessView v-else-if="context.isSpace && !context.space" />
      <RouterView v-else />
    </main>
  </div>
</template>
