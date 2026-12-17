<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { storeToRefs } from "pinia";
import { useHealthStore } from "@/stores/health";

const { t } = useI18n();
const health = useHealthStore();
const { state } = storeToRefs(health);

const dot: Record<typeof state.value, string> = {
  loading: "bg-slate-400",
  ok: "bg-emerald-500",
  unavailable: "bg-amber-500",
  error: "bg-red-500",
};

onMounted(() => void health.check());
</script>

<template>
  <section class="space-y-6">
    <div>
      <h1 class="text-3xl font-bold">{{ t("app.name") }}</h1>
      <p class="mt-2 text-slate-600 dark:text-slate-400">{{ t("app.tagline") }}</p>
    </div>
    <div class="flex items-center gap-3 text-sm">
      <span class="text-slate-500">{{ t("health.label") }}:</span>
      <span class="flex items-center gap-2" data-test="health" :data-state="state">
        <span class="inline-block size-2.5 rounded-full" :class="dot[state]" />
        {{ t(`health.${state}`) }}
      </span>
      <button
        v-if="state !== 'ok' && state !== 'loading'"
        type="button"
        class="rounded border border-slate-300 px-2 py-0.5 hover:bg-slate-100 dark:border-slate-700 dark:hover:bg-slate-800"
        @click="health.check()"
      >
        {{ t("health.retry") }}
      </button>
    </div>
  </section>
</template>
