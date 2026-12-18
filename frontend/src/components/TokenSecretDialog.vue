<script setup lang="ts">
import { useI18n } from "vue-i18n";
import McpConnect from "./McpConnect.vue";
import SecretBox from "./SecretBox.vue";

defineProps<{ secret: string }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
</script>

<template>
  <div class="fixed inset-0 z-10 flex items-center justify-center bg-black/40 p-4" data-test="secret-dialog">
    <div role="dialog" aria-modal="true" class="w-full max-w-2xl space-y-4 rounded bg-white p-6 shadow dark:bg-slate-900">
      <h2 class="text-xl font-semibold">{{ t("tokens.createdTitle") }}</h2>
      <p class="text-sm">{{ t("tokens.secretOnce") }}</p>
      <SecretBox :value="secret" />
      <McpConnect :secret="secret" />
      <div class="text-right">
        <button type="button" data-test="close" class="btn-primary" @click="emit('close')">{{ t("common.done") }}</button>
      </div>
    </div>
  </div>
</template>
