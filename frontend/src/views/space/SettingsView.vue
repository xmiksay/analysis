<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useSettingsStore } from "@/stores/settings";
import AccessSettings from "./settings/AccessSettings.vue";
import GeneralSettings from "./settings/GeneralSettings.vue";
import OidcSettings from "./settings/OidcSettings.vue";
import SharingSettings from "./settings/SharingSettings.vue";
import SmtpSettings from "./settings/SmtpSettings.vue";

type Tab = "general" | "auth" | "email" | "access" | "sharing";

const { t } = useI18n();
const context = useContextStore();
const store = useSettingsStore();
const { message, run } = useAction();

const isOwner = computed(() => context.role === "owner");
const tab = ref<Tab>("general");
const TABS: Tab[] = ["general", "auth", "email", "access", "sharing"];

// Only owners may read the identity provider, mail and access configuration.
onMounted(() => {
  if (isOwner.value) void run(store.load);
});
</script>

<template>
  <section class="space-y-6">
    <h1 class="text-2xl font-bold">{{ t("nav.settings") }}</h1>

    <nav v-if="isOwner" class="flex flex-wrap gap-2 border-b border-slate-200 dark:border-slate-800" data-test="tabs">
      <button
        v-for="name in TABS"
        :key="name"
        type="button"
        :data-test="`tab-${name}`"
        class="-mb-px border-b-2 px-3 py-1.5 text-sm"
        :class="tab === name ? 'border-blue-700 font-semibold' : 'border-transparent text-slate-500'"
        @click="tab = name"
      >
        {{ t(`settings.tabs.${name}`) }}
      </button>
    </nav>

    <GeneralSettings v-if="tab === 'general'" />
    <SharingSettings v-else-if="tab === 'sharing'" />
    <template v-else>
      <p v-if="message" data-test="settings-error" class="error">{{ message }}</p>
      <template v-else-if="store.settings">
        <OidcSettings v-if="tab === 'auth'" :saved="store.settings.oidc" />
        <SmtpSettings v-else-if="tab === 'email'" :saved="store.settings.smtp" />
        <AccessSettings v-else :saved="store.settings.access" />
      </template>
    </template>
  </section>
</template>
