<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { mcpCommand, mcpUrl, TOKEN_PLACEHOLDER } from "@/mcp";
import CopyButton from "./CopyButton.vue";

/** "Connect MCP": this space's endpoint and the Claude Code command; `secret` fills in the token (shown once). */
const props = defineProps<{ secret?: string }>();
const { t } = useI18n();

const origin = window.location.origin;
const url = mcpUrl(origin);
const command = computed(() => mcpCommand(origin, props.secret || TOKEN_PLACEHOLDER));
</script>

<template>
  <section class="space-y-2 text-sm" data-test="mcp-connect">
    <h2 class="font-semibold">{{ t("tokens.mcpTitle") }}</h2>
    <p>{{ t("tokens.mcpHint") }}</p>
    <div class="flex items-center gap-2">
      <span class="text-slate-500">URL</span>
      <code data-test="mcp-url" class="min-w-0 flex-1 break-all">{{ url }}</code>
      <CopyButton :text="url" />
    </div>
    <p>{{ secret ? t("tokens.mcpCommand") : t("tokens.mcpCommandPlaceholder", { placeholder: TOKEN_PLACEHOLDER }) }}</p>
    <div class="flex items-start gap-2">
      <pre data-test="mcp-command" class="min-w-0 flex-1 overflow-x-auto rounded bg-slate-100 p-2 text-xs dark:bg-slate-800">{{ command }}</pre>
      <CopyButton :text="command" />
    </div>
    <p class="text-xs text-slate-500">{{ t("tokens.mcpRole") }}</p>
  </section>
</template>
