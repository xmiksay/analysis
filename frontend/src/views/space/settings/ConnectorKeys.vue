<script setup lang="ts">
import { onMounted, reactive, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { ConnectorKeyState } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useConnectorKeysStore } from "@/stores/connectorKeys";

/**
 * The admin's connector API keys (docs/api/series.md → Connectors): per provider whether a key is set, its last 4
 * characters, when and by whom; a write-only input saves or replaces it, a confirmed button deletes it.
 */
const { t, locale } = useI18n();
const store = useConnectorKeysStore();
const load = useAction();
const act = useAction();

/** The typed key per provider: never filled from the server, cleared after a save. */
const typed = reactive<Record<string, string>>({});
/** The success line of the last action and the provider it belongs to. */
const notice = ref<{ provider: string; text: string } | null>(null);
/** The provider the last action's error belongs to. */
const failed = ref("");

onMounted(() => void load.run(store.load));

async function save(provider: string) {
  notice.value = null;
  failed.value = provider;
  let due = 0;
  if (await act.run(async () => (due = await store.save(provider, (typed[provider] ?? "").trim())))) {
    typed[provider] = "";
    notice.value = { provider, text: t("settings.connectorKeys.saved", { n: due }) };
  }
}

async function remove(provider: string) {
  notice.value = null;
  failed.value = provider;
  if (await act.run(() => store.remove(provider))) notice.value = { provider, text: t("settings.connectorKeys.removed") };
}

function state(k: ConnectorKeyState): string {
  if (!k.set) return t("settings.connectorKeys.notSet");
  const parts = [k.last4 ? t("settings.connectorKeys.endsWith", { last4: k.last4 }) : t("settings.connectorKeys.set")];
  if (k.set_at) parts.push(formatDate(k.set_at, locale.value));
  if (k.set_by) parts.push(k.set_by.label);
  return parts.join(" · ");
}
</script>

<template>
  <section class="space-y-4" data-test="connector-keys">
    <p class="text-sm text-slate-600 dark:text-slate-400">{{ t("settings.connectorKeys.intro") }}</p>
    <p v-if="load.message.value" class="error" data-test="keys-error">{{ load.message.value }}</p>
    <form
      v-for="k in store.keys"
      :key="k.provider"
      class="space-y-2 border-b border-slate-200 pb-4 dark:border-slate-800"
      :data-test="`key-${k.provider}`"
      @submit.prevent="save(k.provider)"
    >
      <div class="flex flex-wrap items-baseline gap-2">
        <h2 class="text-lg font-semibold">{{ t(`settings.connectorKeys.providers.${k.provider}`) }}</h2>
        <code class="text-xs text-slate-500">{{ k.provider }}</code>
        <span class="text-sm" :class="k.set ? '' : 'text-slate-500'" data-test="key-state">{{ state(k) }}</span>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <label class="sr-only" :for="`key-input-${k.provider}`">{{ t("settings.connectorKeys.key") }}</label>
        <input
          :id="`key-input-${k.provider}`"
          v-model="typed[k.provider]"
          data-test="key-input"
          type="password"
          autocomplete="off"
          spellcheck="false"
          class="input max-w-md flex-1"
          :placeholder="k.set ? t('settings.connectorKeys.replacePlaceholder') : t('settings.connectorKeys.key')"
        />
        <button type="submit" class="btn-primary" data-test="key-save" :disabled="act.busy.value || !(typed[k.provider] ?? '').trim()">
          {{ k.set ? t("settings.connectorKeys.replace") : t("common.save") }}
        </button>
        <ConfirmButton
          v-if="k.set"
          :message="t('settings.connectorKeys.confirmRemove', { provider: k.provider })"
          :disabled="act.busy.value"
          data-test="key-remove"
          @confirm="remove(k.provider)"
        >
          {{ t("settings.connectorKeys.remove") }}
        </ConfirmButton>
      </div>
      <p v-if="act.message.value && failed === k.provider" class="error" role="alert" data-test="error">{{ act.message.value }}</p>
      <p v-else-if="notice?.provider === k.provider" class="text-sm text-emerald-700 dark:text-emerald-400" data-test="notice">
        {{ notice.text }}
      </p>
    </form>
    <p class="text-sm text-slate-500">{{ t("settings.connectorKeys.hint") }}</p>
  </section>
</template>
