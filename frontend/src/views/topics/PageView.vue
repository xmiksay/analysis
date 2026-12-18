<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import Backlinks from "@/components/content/Backlinks.vue";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import TagChips from "@/components/content/TagChips.vue";
import { useAction } from "@/composables/useAction";
import { topicPath } from "@/content/links";
import { formatDate } from "@/format";
import { usePagesStore, type PageRef } from "@/stores/pages";
import { useTopicsStore } from "@/stores/topics";
import VersionHistory from "./VersionHistory.vue";

/** An overview page (`/topics/:slug/overview/:page`) or, without `page`, the topic's review. */
const props = defineProps<{ slug: string; page?: string }>();
const { t, locale } = useI18n();
const store = usePagesStore();
const topics = useTopicsStore();
const load = useAction();

const target = computed<PageRef>(() => ({ topic: props.slug, page: props.page ?? null }));
const p = computed(() => {
  const c = store.current;
  return c && c.topic === props.slug && (c.slug ?? null) === target.value.page ? c : null;
});
const title = computed(() =>
  p.value?.kind === "review" ? t("topics.reviewOf", { topic: topics.title(props.slug) }) : (p.value?.title ?? ""),
);

watch(target, (r) => void load.run(() => store.load(r)), { immediate: true });
topics.load().catch(() => undefined);
</script>

<template>
  <LoadState :action="load" :ready="!!p">
    <article v-if="p" class="space-y-6">
      <DetailHeader :title="title">
        <RouterLink :to="topicPath(slug)" class="link" data-test="topic">{{ topics.title(slug) }}</RouterLink>
        <span data-test="meta">{{ t("history.version", { at: formatDate(p.version_at, locale) }) }} · {{ p.author.label }}</span>
        <Badge v-if="p.stale" tone="amber" data-test="stale">{{ t("content.stale", { n: p.newer_analyses }) }}</Badge>
      </DetailHeader>
      <p v-if="p.stale" class="text-sm text-amber-700 dark:text-amber-300" data-test="stale-info">
        {{ t("content.staleInfo", { n: p.newer_analyses }) }}
        <RouterLink :to="{ path: '/analyses', query: { topic: slug } }" class="link">{{ t("nav.analyses") }}</RouterLink>
      </p>
      <TagChips :tags="p.tags" />
      <section v-if="p.summary" class="rounded bg-slate-100 p-4 dark:bg-slate-900" data-test="summary">
        <Markdown :source="p.summary" :linked-news="p.linked_news" />
      </section>
      <Markdown :source="p.body" :linked-news="p.linked_news" data-test="body" />
      <Backlinks :backlinks="p.backlinks" :total="p.backlinks_total" />
      <VersionHistory :target="target" />
    </article>
  </LoadState>
</template>
