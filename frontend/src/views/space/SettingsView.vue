<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute, useRouter } from "vue-router";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useSettingsStore } from "@/stores/settings";
import AccessSettings from "./settings/AccessSettings.vue";
import ConnectorKeys from "./settings/ConnectorKeys.vue";
import GeneralSettings from "./settings/GeneralSettings.vue";
import OidcSettings from "./settings/OidcSettings.vue";
import SharingSettings from "./settings/SharingSettings.vue";
import SmtpSettings from "./settings/SmtpSettings.vue";

type Tab = "general" | "auth" | "email" | "access" | "sharing" | "connectors";

const { t } = useI18n();
const route = useRoute();
const router = useRouter();
const context = useContextStore();
const store = useSettingsStore();
const { message, run } = useAction();

const isOwner = computed(() => context.role === "owner");
// Admins (the only others who reach this page) get the general and connector key tabs.
const tabs = computed<Tab[]>(() =>
  isOwner.value ? ["general", "auth", "email", "access", "sharing", "connectors"] : ["general", "connectors"],
);
// The tab lives in the query (`?tab=connectors`: the series page's link to a missing key), so back / forward, a
// reload and a link opened on this page land on it.
const fromQuery = (q: unknown): Tab => tabs.value.find((n) => n === q) ?? "general";
const tab = ref<Tab>(fromQuery(route.query.tab));
watch(
  () => route.query.tab,
  (q) => (tab.value = fromQuery(q)),
);

function select(name: Tab) {
  tab.value = name;
  void router.replace({ query: name === "general" ? {} : { tab: name } });
}

// Only owners may read the identity provider, mail and access configuration.
onMounted(() => {
  if (isOwner.value) void run(store.load);
});
</script>

<template>
  <section class="space-y-6">
    <h1 class="text-2xl font-bold">{{ t("nav.settings") }}</h1>

    <nav class="flex flex-wrap gap-2 border-b border-slate-200 dark:border-slate-800" data-test="tabs">
      <button
        v-for="name in tabs"
        :key="name"
        type="button"
        :data-test="`tab-${name}`"
        class="-mb-px border-b-2 px-3 py-1.5 text-sm"
        :class="tab === name ? 'border-blue-700 font-semibold' : 'border-transparent text-slate-500'"
        @click="select(name)"
      >
        {{ t(`settings.tabs.${name}`) }}
      </button>
    </nav>

    <GeneralSettings v-if="tab === 'general'" />
    <SharingSettings v-else-if="tab === 'sharing'" />
    <ConnectorKeys v-else-if="tab === 'connectors'" />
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
