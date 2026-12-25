<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import AppFooter from "@/components/layout/AppFooter.vue";
import AppHeader from "@/components/layout/AppHeader.vue";
import SaveNotice from "@/components/SaveNotice.vue";
import FollowedSpaces from "@/components/layout/FollowedSpaces.vue";
import TopicTree from "@/components/layout/TopicTree.vue";
import { useContextStore } from "@/stores/context";
import NoAccessView from "@/views/space/NoAccessView.vue";

const { t } = useI18n();
const context = useContextStore();
const route = useRoute();
const noAccess = computed(() => context.isSpace && !context.space && route.name !== "invite");
const sidebar = computed(() => !context.failed && !!context.space);
/** The topic tree as a drawer on narrow screens. */
const drawer = ref(false);
const aside = ref<HTMLElement | null>(null);
/** What had focus when the drawer opened (the toggle): it gets it back when the drawer is dismissed. */
let opener: HTMLElement | null = null;

async function openDrawer() {
  opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  drawer.value = true;
  document.addEventListener("keydown", onKeydown);
  await nextTick();
  aside.value?.focus();
}

/** `restore`: dismissed (Escape, backdrop, toggle), not left by navigating. */
function closeDrawer(restore: boolean) {
  if (!drawer.value) return;
  drawer.value = false;
  document.removeEventListener("keydown", onKeydown);
  if (restore) opener?.focus();
  opener = null;
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") closeDrawer(true);
}

const toggleDrawer = () => (drawer.value ? closeDrawer(true) : void openDrawer());

watch(
  () => route.fullPath,
  () => closeDrawer(false),
);
onBeforeUnmount(() => document.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="flex min-h-screen flex-col bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
    <AppHeader :sidebar="sidebar" :drawer="drawer" @toggle-sidebar="toggleDrawer" />
    <div class="mx-auto flex w-full max-w-7xl flex-1 gap-8 px-4 py-8">
      <div v-if="sidebar && drawer" class="fixed inset-0 z-20 bg-black/40 lg:hidden" data-test="drawer-backdrop" @click="closeDrawer(true)"></div>
      <aside
        v-if="sidebar"
        id="topic-drawer"
        ref="aside"
        data-test="sidebar"
        :tabindex="drawer ? -1 : undefined"
        class="lg:static lg:z-auto lg:block lg:w-60 lg:shrink-0 lg:overflow-visible lg:bg-transparent lg:p-0 lg:shadow-none dark:lg:bg-transparent"
        :class="drawer ? 'fixed inset-y-0 left-0 z-30 block w-72 overflow-y-auto bg-white p-4 shadow dark:bg-slate-900' : 'hidden'"
      >
        <div class="space-y-6">
          <TopicTree />
          <FollowedSpaces />
        </div>
      </aside>
      <main class="min-w-0 flex-1">
        <p v-if="context.failed" data-test="boot-error" class="error">{{ t("errors.boot") }}</p>
        <NoAccessView v-else-if="noAccess" />
        <template v-else>
          <SaveNotice />
          <RouterView />
        </template>
      </main>
    </div>
    <AppFooter />
  </div>
</template>
