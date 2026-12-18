<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { VersionView } from "@/api/types";
import Badge from "@/components/content/Badge.vue";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { pageKey, usePagesStore, type PageRef } from "@/stores/pages";
import DiffView from "./DiffView.vue";

const props = defineProps<{ target: PageRef }>();
const { t, locale } = useI18n();
const store = usePagesStore();
const list = useAction();
const more = useAction();
const open = useAction();

const selected = ref<VersionView | null>(null);
/** The version before the selected one (the list is newest first); null for the first version. */
const previous = ref<VersionView | null>(null);
const mode = ref<"rendered" | "diff">("diff");

const selectedIndex = computed(() => store.versions.findIndex((v) => v.id === selected.value?.id));

/** Bumped by every selection and target change: only the latest selection lands. */
let selecting = 0;

async function select(id: string): Promise<void> {
  const target = props.target;
  const mine = ++selecting;
  const index = store.versions.findIndex((v) => v.id === id);
  await open.run(async () => {
    // Past the loaded list's end the predecessor is fetched by its offset; there is none for the oldest version.
    let prevId = store.versions[index + 1]?.id ?? null;
    if (!prevId && index + 1 < store.versionsTotal) prevId = await store.versionIdAt(target, index + 1);
    const [v, p] = await Promise.all([
      store.version(target, id),
      prevId ? store.version(target, prevId) : Promise.resolve(null),
    ]);
    if (mine !== selecting) return;
    selected.value = v;
    previous.value = p;
  });
}

const close = () => (selected.value = null);

watch(
  () => pageKey(props.target),
  () => {
    selecting++;
    selected.value = null;
    void list.run(() => store.loadVersions(props.target));
  },
  { immediate: true },
);
</script>

<template>
  <section class="space-y-3" data-test="history">
    <h2 class="text-lg font-semibold">{{ t("history.title") }}</h2>
    <p v-if="list.message.value" class="error">{{ list.message.value }}</p>
    <ul class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="(v, i) in store.versions" :key="v.id" class="flex flex-wrap items-baseline gap-x-3 py-2" :data-test="`version-${v.id}`">
        <button
          type="button"
          class="link"
          :class="{ 'font-semibold': selectedIndex === i }"
          :aria-pressed="selectedIndex === i"
          @click="select(v.id)"
        >
          {{ formatDate(v.created_at, locale) }}
        </button>
        <span class="text-slate-500">{{ v.author.label }}</span>
        <Badge v-if="v.current" tone="green">{{ t("history.current") }}</Badge>
      </li>
    </ul>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button
      v-if="store.moreVersions"
      type="button"
      class="btn"
      data-test="more-versions"
      :disabled="more.busy.value || list.busy.value"
      @click="more.run(store.loadMoreVersions)"
    >
      {{ t("common.loadMore") }}
    </button>
    <p v-if="open.message.value" class="error">{{ open.message.value }}</p>

    <div v-if="selected" class="space-y-3 rounded border border-slate-200 p-4 dark:border-slate-800" data-test="version">
      <div class="flex flex-wrap items-center gap-2 text-sm">
        <span class="font-semibold">{{ t("history.version", { at: formatDate(selected.created_at, locale) }) }}</span>
        <span class="text-slate-500">{{ selected.author.label }}</span>
        <div class="ml-auto flex gap-2">
          <button type="button" class="btn" data-test="show-diff" :aria-pressed="mode === 'diff'" @click="mode = 'diff'">
            {{ t("history.diff") }}
          </button>
          <button type="button" class="btn" data-test="show-rendered" :aria-pressed="mode === 'rendered'" @click="mode = 'rendered'">
            {{ t("history.rendered") }}
          </button>
          <button type="button" class="btn" @click="close">{{ t("common.close") }}</button>
        </div>
      </div>
      <template v-if="mode === 'diff'">
        <p class="text-xs text-slate-500">{{ previous ? t("history.againstPrevious") : t("history.first") }}</p>
        <DiffView :before="previous?.body ?? ''" :after="selected.body" />
      </template>
      <template v-else>
        <Markdown v-if="selected.summary" :source="selected.summary" class="prose-sm" />
        <Markdown :source="selected.body" />
      </template>
    </div>
  </section>
</template>
