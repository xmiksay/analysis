<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import type { SpaceSettings } from "@/api/types";
import { useAction } from "@/composables/useAction";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ saved: SpaceSettings["smtp"] }>();
const { t } = useI18n();
const store = useSettingsStore();
const { busy, message, run } = useAction();

/** Write-only (it carries the SMTP password): left empty, the stored URL stays. */
const url = ref("");
const from = ref(props.saved.from ?? "");
/** The success line of the last action. */
const notice = ref("");

async function act(action: () => Promise<void>, success: string) {
  notice.value = "";
  if (await run(action)) notice.value = t(success);
}

async function submit() {
  await act(() => store.saveSmtp(from.value.trim(), url.value.trim() || undefined), "common.saved");
  if (notice.value) url.value = "";
}

async function clear() {
  if (!window.confirm(t("settings.smtp.confirmRemove"))) return;
  await act(store.clearSmtp, "settings.smtp.removed");
  if (notice.value) from.value = store.settings?.smtp.from ?? "";
}
</script>

<template>
  <form class="space-y-4" data-test="smtp-form" @submit.prevent="submit">
    <p data-test="smtp-state" class="text-sm">
      {{ saved.smtp_set ? t("settings.smtp.set") : t("settings.smtp.notSet") }}
    </p>
    <label class="flex flex-col gap-1 text-sm">
      {{ t("settings.smtp.url") }}
      <input
        v-model="url"
        data-test="smtp-url"
        type="password"
        autocomplete="off"
        class="input max-w-lg"
        :placeholder="saved.smtp_set ? t('settings.unchanged') : 'smtps://user:password@smtp.example.com'"
      />
    </label>
    <p class="text-sm text-slate-500">{{ t("settings.smtp.urlHint") }}</p>
    <label class="flex flex-col gap-1 text-sm">
      {{ t("settings.smtp.from") }}
      <input v-model="from" data-test="smtp-from" required class="input max-w-lg" />
    </label>

    <div class="flex flex-wrap gap-2">
      <button type="submit" class="btn-primary" :disabled="busy">{{ t("common.save") }}</button>
      <button
        v-if="saved.smtp_set"
        type="button"
        data-test="smtp-test"
        class="btn"
        :disabled="busy"
        @click="act(store.testSmtp, 'settings.smtp.testSent')"
      >
        {{ t("settings.smtp.test") }}
      </button>
      <button v-if="saved.smtp_set" type="button" data-test="smtp-remove" class="btn-danger" :disabled="busy" @click="clear">
        {{ t("settings.smtp.remove") }}
      </button>
    </div>
    <p v-if="message" data-test="error" class="error">{{ message }}</p>
    <p v-else-if="notice" data-test="notice" class="text-sm text-emerald-700 dark:text-emerald-400">{{ notice }}</p>
  </form>
</template>
