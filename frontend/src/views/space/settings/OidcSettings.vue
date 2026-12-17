<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { SpaceSettings } from "@/api/types";
import CopyButton from "@/components/CopyButton.vue";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ saved: SpaceSettings["oidc"] }>();
const { t } = useI18n();
const store = useSettingsStore();
const context = useContextStore();
const { busy, message, run } = useAction();

const issuer = ref(props.saved.issuer);
const clientId = ref(props.saved.client_id);
/** Write-only: left empty, the stored secret stays. */
const clientSecret = ref("");
const done = ref(false);

const issuerChanged = computed(() => props.saved.issuer !== "" && issuer.value.trim() !== props.saved.issuer);

async function submit() {
  const changed = issuerChanged.value;
  done.value = await run(() => store.saveOidc(issuer.value.trim(), clientId.value.trim(), clientSecret.value || undefined));
  if (done.value) clientSecret.value = "";
  // A new issuer ended our own session too: reload the context to show the logged-out state.
  if (done.value && changed) await context.load();
}
</script>

<template>
  <form class="space-y-4" data-test="oidc-form" @submit.prevent="submit">
    <div class="space-y-1 text-sm">
      <div>{{ t("settings.oidc.redirectUri") }}</div>
      <div class="flex items-center gap-2">
        <code data-test="redirect-uri" class="min-w-0 break-all rounded bg-slate-100 px-2 py-1 dark:bg-slate-800">{{
          saved.redirect_uri
        }}</code>
        <CopyButton :text="saved.redirect_uri" />
      </div>
      <p class="text-slate-500">{{ t("settings.oidc.redirectHint") }}</p>
    </div>

    <label class="flex flex-col gap-1 text-sm">
      {{ t("settings.oidc.issuer") }}
      <input v-model="issuer" data-test="issuer" type="url" required class="input max-w-lg" />
    </label>
    <p v-if="issuerChanged" data-test="issuer-warning" class="text-sm text-amber-700 dark:text-amber-400">
      {{ t("settings.oidc.issuerWarning") }}
    </p>
    <label class="flex flex-col gap-1 text-sm">
      {{ t("settings.oidc.clientId") }}
      <input v-model="clientId" data-test="client-id" required class="input max-w-lg" />
    </label>
    <label class="flex flex-col gap-1 text-sm">
      {{ t("settings.oidc.clientSecret") }}
      <input
        v-model="clientSecret"
        data-test="client-secret"
        type="password"
        autocomplete="new-password"
        class="input max-w-lg"
        :placeholder="saved.client_secret_set ? t('settings.unchanged') : ''"
        @input="done = false"
      />
    </label>

    <button type="submit" class="btn-primary" :disabled="busy">{{ t("common.save") }}</button>
    <p v-if="message" data-test="error" class="error">{{ message }}</p>
    <p v-else-if="done" class="text-sm text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</p>
  </form>
</template>
