<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import type { AccessMode, AccessPolicy, Role } from "@/api/types";
import RoleSelect from "@/components/RoleSelect.vue";
import { useAction } from "@/composables/useAction";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ saved: AccessPolicy }>();
const { t } = useI18n();
const store = useSettingsStore();
const { busy, message, run } = useAction();

const MODES: AccessMode[] = ["invite_only", "open", "idp"];
/** What an open space may hand out without an invitation. */
const DEFAULT_ROLES: Role[] = ["viewer", "editor"];

const mode = ref<AccessMode>(props.saved.mode);
const defaultRole = ref<Role>(props.saved.default_role);
const domains = ref(props.saved.allowed_email_domains.join("\n"));
const done = ref(false);

async function submit() {
  const list = domains.value
    .split("\n")
    .map((d) => d.trim())
    .filter(Boolean);
  done.value = await run(() =>
    store.saveAccess({ mode: mode.value, default_role: defaultRole.value, allowed_email_domains: list }),
  );
}
</script>

<template>
  <form class="space-y-4" data-test="access-form" @submit.prevent="submit" @input="done = false">
    <fieldset class="space-y-3">
      <legend class="sr-only">{{ t("settings.access.mode") }}</legend>
      <label v-for="m in MODES" :key="m" class="flex gap-2 text-sm">
        <input v-model="mode" type="radio" name="mode" :value="m" :data-test="`mode-${m}`" class="mt-1" />
        <span>
          <span class="font-semibold">{{ t(`settings.access.modes.${m}`) }}</span>
          <span class="block text-slate-500">{{ t(`settings.access.explain.${m}`) }}</span>
        </span>
      </label>
    </fieldset>

    <div v-if="mode === 'open'" class="space-y-3" data-test="open-options">
      <label class="flex flex-col gap-1 text-sm">
        {{ t("settings.access.defaultRole") }}
        <RoleSelect v-model="defaultRole" :roles="DEFAULT_ROLES" class="max-w-xs" />
      </label>
      <label class="flex flex-col gap-1 text-sm">
        {{ t("settings.access.domains") }}
        <textarea v-model="domains" data-test="domains" rows="4" class="input max-w-lg" placeholder="example.com" />
        <span class="text-slate-500">{{ t("settings.access.domainsHint") }}</span>
      </label>
    </div>

    <button type="submit" class="btn-primary" :disabled="busy">{{ t("common.save") }}</button>
    <p v-if="message" data-test="error" class="error">{{ message }}</p>
    <p v-else-if="done" class="text-sm text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</p>
  </form>
</template>
