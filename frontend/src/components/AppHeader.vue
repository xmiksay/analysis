<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Role } from "@/api/types";
import { LOCALES, setLocale, type Locale } from "@/i18n";
import { useContextStore } from "@/stores/context";
import { useAction } from "@/composables/useAction";

const { t, locale } = useI18n();
const context = useContextStore();
const logout = useAction();

const NAV: { name: string; minRole: Role }[] = [
  { name: "members", minRole: "viewer" },
  { name: "invitations", minRole: "admin" },
  { name: "tokens", minRole: "admin" },
  { name: "settings", minRole: "admin" },
];
const nav = computed(() => (context.space ? NAV.filter((n) => context.can(n.minRole)) : []));
const title = computed(() => context.space?.name ?? t("app.name"));

function onLocale(event: Event) {
  setLocale((event.target as HTMLSelectElement).value as Locale);
}
</script>

<template>
  <header class="border-b border-slate-200 dark:border-slate-800">
    <div class="mx-auto flex max-w-5xl flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
      <RouterLink to="/" data-test="title" class="font-semibold">{{ title }}</RouterLink>
      <nav v-if="nav.length" class="flex gap-4 text-sm" data-test="nav">
        <RouterLink v-for="n in nav" :key="n.name" :to="{ name: n.name }" active-class="font-semibold">
          {{ t(`nav.${n.name}`) }}
        </RouterLink>
      </nav>
      <div class="ml-auto flex items-center gap-3 text-sm">
        <template v-if="context.user">
          <a v-if="context.isSpace" :href="context.baseUrl" class="hover:underline">{{ t("nav.mySpaces") }}</a>
          <span data-test="user" class="text-slate-500">{{ context.user.email ?? context.user.name }}</span>
          <button type="button" class="btn" :disabled="logout.busy.value" @click="logout.run(context.logout)">
            {{ t("auth.logout") }}
          </button>
          <span v-if="logout.message.value" class="error">{{ logout.message.value }}</span>
        </template>
        <label class="flex items-center gap-2">
          <span class="sr-only">{{ t("locale.label") }}</span>
          <select :value="locale" class="input" @change="onLocale">
            <option v-for="l in LOCALES" :key="l" :value="l">{{ l.toUpperCase() }}</option>
          </select>
        </label>
      </div>
    </div>
  </header>
</template>
