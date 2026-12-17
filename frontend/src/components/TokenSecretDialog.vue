<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import SecretBox from "./SecretBox.vue";

const props = defineProps<{ secret: string }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const mcpUrl = `${window.location.origin}/api/mcp`;
const header = computed(() => `Authorization: Bearer ${props.secret}`);
</script>

<template>
  <div class="fixed inset-0 z-10 flex items-center justify-center bg-black/40 p-4" data-test="secret-dialog">
    <div role="dialog" aria-modal="true" class="w-full max-w-xl space-y-4 rounded bg-white p-6 shadow dark:bg-slate-900">
      <h2 class="text-xl font-semibold">{{ t("tokens.createdTitle") }}</h2>
      <p class="text-sm">{{ t("tokens.secretOnce") }}</p>
      <SecretBox :value="secret" />
      <div class="space-y-2 text-sm">
        <h3 class="font-semibold">{{ t("tokens.mcpTitle") }}</h3>
        <p>{{ t("tokens.mcpHint") }}</p>
        <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
          <dt class="text-slate-500">URL</dt>
          <dd><code data-test="mcp-url" class="break-all">{{ mcpUrl }}</code></dd>
          <dt class="text-slate-500">{{ t("tokens.header") }}</dt>
          <dd><code class="break-all">{{ header }}</code></dd>
        </dl>
      </div>
      <div class="text-right">
        <button type="button" data-test="close" class="btn-primary" @click="emit('close')">{{ t("common.done") }}</button>
      </div>
    </div>
  </div>
</template>
