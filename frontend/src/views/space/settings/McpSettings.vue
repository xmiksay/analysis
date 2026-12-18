<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { buildPatch, isEmptyPatch } from "@/forms/patch";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";

/** The space's MCP switches (admin+, people only): the remove tools and the tools' output schemas. */
const { t } = useI18n();
const context = useContextStore();
const store = useSpaceStore();
const { busy, message, run } = useAction();

type Switches = { mcp_remove_tools: boolean; mcp_output_schemas: boolean };
const SWITCHES = ["mcp_remove_tools", "mcp_output_schemas"] as const;

const stored = (): Switches => ({
  mcp_remove_tools: context.space?.mcp_remove_tools ?? false,
  mcp_output_schemas: context.space?.mcp_output_schemas ?? false,
});
const model = ref<Switches>(stored());
const done = ref(false);

async function submit() {
  const body = buildPatch(stored(), model.value);
  if (isEmptyPatch(body)) {
    done.value = true;
    return;
  }
  done.value = await run(() => store.update(body));
}
</script>

<template>
  <form class="space-y-3" data-test="mcp-form" @submit.prevent="submit" @change="done = false">
    <h2 class="text-xl font-semibold">{{ t("settings.mcp.title") }}</h2>
    <label v-for="s in SWITCHES" :key="s" class="flex gap-2 text-sm">
      <input v-model="model[s]" type="checkbox" class="mt-1" :data-test="s" />
      <span>
        <span class="font-semibold">{{ t(`settings.mcp.${s}`) }}</span>
        <span class="block text-slate-500">{{ t(`settings.mcp.explain.${s}`) }}</span>
      </span>
    </label>
    <button type="submit" class="btn-primary" :disabled="busy">{{ t("common.save") }}</button>
    <p v-if="message" data-test="mcp-error" class="error">{{ message }}</p>
    <p v-else-if="done" class="text-sm text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</p>
  </form>
</template>
