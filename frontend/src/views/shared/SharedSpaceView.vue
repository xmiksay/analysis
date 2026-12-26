<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useFollowsStore } from "@/stores/follows";
import { useSharedStore } from "@/stores/shared";
import SharedUnavailable from "./SharedUnavailable.vue";

/** The frame of a followed space's reader views (`/@{space}/…`): which space is read, its sections, the way back. */
const props = defineProps<{ space: string }>();
const { t } = useI18n();
const store = useSharedStore();
const context = useContextStore();
const follows = useFollowsStore();
const load = useAction();

const tree = computed(() => (store.tree?.space.slug === props.space.toLowerCase() ? store.tree : null));
/** Unknown, not followed or no longer shared look alike (404). */
const unavailable = computed(() => load.error.value?.status === 404);

watch(() => props.space.toLowerCase(), (space) => void load.run(() => store.loadTree(space)), { immediate: true });
/** Its news link shows only while it shares news (phase 15). */
const news = ref(false);
watch(
  () => tree.value?.space.slug,
  async (slug) => {
    news.value = false;
    if (!slug) return;
    const shared = await store.sharesNews(slug);
    if (tree.value?.space.slug === slug) news.value = shared;
  },
  { immediate: true },
);
// A space that stopped sharing may still be listed in the sidebar: reload it (secondary, a failure keeps the list).
watch(unavailable, (gone) => void (gone && follows.load(true).catch(() => undefined)));
</script>

<template>
  <section class="space-y-6">
    <div
      class="flex flex-wrap items-center gap-x-4 gap-y-2 rounded border border-indigo-200 bg-indigo-50 px-4 py-2 text-sm dark:border-indigo-900 dark:bg-indigo-950"
      data-test="shared-bar"
    >
      <span class="font-semibold text-indigo-900 dark:text-indigo-200" data-test="shared-label">
        {{ t("shared.label", { name: tree?.space.name ?? space }) }}
      </span>
      <nav v-if="tree" class="flex flex-wrap gap-x-3 gap-y-1" data-test="shared-nav">
        <RouterLink :to="`/@${tree.space.slug}/`" class="link">{{ t("shared.topics") }}</RouterLink>
        <RouterLink :to="`/@${tree.space.slug}/analyses`" class="link">{{ t("shared.analyses") }}</RouterLink>
        <RouterLink :to="`/@${tree.space.slug}/digests`" class="link">{{ t("shared.digests") }}</RouterLink>
        <RouterLink v-if="news" :to="`/@${tree.space.slug}/news`" class="link" data-test="shared-news-link">{{ t("shared.news") }}</RouterLink>
      </nav>
      <RouterLink to="/" class="link ml-auto" data-test="shared-back">{{ t("shared.back", { name: context.space?.name ?? "" }) }}</RouterLink>
      <p class="w-full text-xs text-slate-500">{{ t("shared.readOnly") }}</p>
    </div>
    <SharedUnavailable v-if="unavailable" :message="t('shared.unavailable')" />
    <p v-else-if="load.message.value" class="error" data-test="error">{{ load.message.value }}</p>
    <RouterView v-else-if="tree" :key="tree.space.slug" />
    <p v-else-if="load.busy.value" class="text-sm text-slate-500" data-test="loading">{{ t("common.loading") }}</p>
  </section>
</template>
