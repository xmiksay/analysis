<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import type { Role } from "@/api/types";
import { LOCALES, setLocale, type Locale } from "@/i18n";
import { useContextStore } from "@/stores/context";
import { useAction } from "@/composables/useAction";

/** `drawer`: the topic tree drawer (narrow screens) is open. */
defineProps<{ sidebar: boolean; drawer: boolean }>();
const emit = defineEmits<{ toggleSidebar: [] }>();
const { t, locale } = useI18n();
const route = useRoute();
const context = useContextStore();
const logout = useAction();

/** Reading sections: every member may read everything. */
const SECTIONS = [
  { name: "dashboard", path: "/" },
  { name: "today", path: "/today" },
  { name: "news", path: "/news" },
  { name: "analyses", path: "/analyses" },
  { name: "digests", path: "/digests" },
  { name: "attachments", path: "/attachments" },
  { name: "feeds", path: "/feeds" },
  { name: "sources", path: "/sources" },
  { name: "series", path: "/series" },
  { name: "markets", path: "/markets" },
  { name: "search", path: "/search" },
  { name: "tags", path: "/tags" },
  { name: "skills", path: "/skills" },
];
const SPACE_MENU: { name: string; minRole: Role }[] = [
  { name: "members", minRole: "viewer" },
  { name: "shares", minRole: "viewer" },
  { name: "feed-tokens", minRole: "viewer" },
  { name: "invitations", minRole: "admin" },
  { name: "tokens", minRole: "admin" },
  { name: "settings", minRole: "admin" },
];
const sections = computed(() => (context.space ? SECTIONS : []));
const spaceMenu = computed(() => (context.space ? SPACE_MENU.filter((n) => context.can(n.minRole)) : []));
const title = computed(() => context.space?.name ?? t("app.name"));

const matches = (path: string) =>
  route.path === path || (path !== "/" && route.path.toLowerCase().startsWith(`${path}/`));
/** The most specific matching section (a section nested in another is not also the outer one). */
const activePath = computed(() => sections.value.map((s) => s.path).filter(matches).sort((a, b) => b.length - a.length)[0]);
const active = (path: string) => path === activePath.value;
const spaceActive = computed(() => spaceMenu.value.some((n) => route.name === n.name));

const menu = ref<HTMLDetailsElement | null>(null);
const closeMenu = () => {
  if (menu.value) menu.value.open = false;
};
watch(() => route.fullPath, closeMenu);

/** The space menu closes on a click outside it and on Escape (focus back on its summary). */
function onDocumentClick(event: MouseEvent) {
  if (menu.value?.open && !menu.value.contains(event.target as Node | null)) closeMenu();
}
function onDocumentKeydown(event: KeyboardEvent) {
  if (event.key !== "Escape" || !menu.value?.open) return;
  closeMenu();
  menu.value.querySelector("summary")?.focus();
}
onMounted(() => {
  document.addEventListener("click", onDocumentClick);
  document.addEventListener("keydown", onDocumentKeydown);
});
onBeforeUnmount(() => {
  document.removeEventListener("click", onDocumentClick);
  document.removeEventListener("keydown", onDocumentKeydown);
});

function onLocale(event: Event) {
  setLocale((event.target as HTMLSelectElement).value as Locale);
}
</script>

<template>
  <header class="border-b border-slate-200 dark:border-slate-800">
    <div class="mx-auto flex max-w-7xl flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
      <button
        v-if="sidebar"
        type="button"
        class="btn lg:hidden"
        data-test="sidebar-toggle"
        :aria-label="t('topics.title')"
        aria-controls="topic-drawer"
        :aria-expanded="drawer"
        @click="emit('toggleSidebar')"
      >
        ☰
      </button>
      <RouterLink to="/" data-test="title" class="font-semibold">{{ title }}</RouterLink>
      <nav v-if="sections.length" class="flex flex-wrap items-center gap-4 text-sm" data-test="nav">
        <RouterLink
          v-for="s in sections"
          :key="s.name"
          :to="s.path"
          :class="{ 'font-semibold': active(s.path) }"
          :aria-current="active(s.path) ? 'page' : undefined"
        >
          {{ t(`nav.${s.name}`) }}
        </RouterLink>
        <details v-if="spaceMenu.length" ref="menu" class="relative" data-test="space-menu">
          <summary class="cursor-pointer select-none" :class="{ 'font-semibold': spaceActive }">{{ t("nav.space") }}</summary>
          <div
            class="absolute left-0 z-20 mt-2 flex w-44 flex-col rounded border border-slate-200 bg-white py-1 shadow dark:border-slate-700 dark:bg-slate-900"
          >
            <RouterLink
              v-for="n in spaceMenu"
              :key="n.name"
              :to="{ name: n.name }"
              class="px-3 py-1 hover:bg-slate-100 dark:hover:bg-slate-800"
              active-class="font-semibold"
            >
              {{ t(`nav.${n.name}`) }}
            </RouterLink>
          </div>
        </details>
      </nav>
      <div class="ml-auto flex items-center gap-3 text-sm">
        <template v-if="context.user">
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
