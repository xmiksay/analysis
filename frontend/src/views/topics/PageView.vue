<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Backlinks from "@/components/content/Backlinks.vue";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import TagChips from "@/components/content/TagChips.vue";
import VersionHistory from "@/components/content/VersionHistory.vue";
import ShareActions from "@/components/shares/ShareActions.vue";
import { useAction } from "@/composables/useAction";
import { topicPath } from "@/content/links";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { usePagesStore, type PageRef } from "@/stores/pages";
import { useTopicsStore } from "@/stores/topics";

/** An overview page (`/topics/:slug/overview/:page`) or, without `page`, the topic's review. */
const props = defineProps<{ slug: string; page?: string }>();
const { t, locale } = useI18n();
const store = usePagesStore();
const topics = useTopicsStore();
const load = useAction();
const remove = useAction();
const context = useContextStore();
const router = useRouter();

const editPath = computed(() => (props.page ? `/topics/${props.slug}/overview/${props.page}/edit` : `/topics/${props.slug}/review/edit`));

async function onDelete() {
  const page = props.page;
  if (page && (await remove.run(() => store.removePage(props.slug, page)))) await router.push(topicPath(props.slug));
}

const target = computed<PageRef>(() => ({ topic: props.slug, page: props.page ?? null }));
const history = computed(() => store.versions(target.value));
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
        <template v-if="context.can('viewer')" #share>
          <ShareActions :kind="page ? 'overview_page' : 'review'" :share-key="page ? `${slug}/${page}` : slug" :title="title" />
        </template>
        <template v-if="context.can('editor')" #actions>
          <RouterLink :to="editPath" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <ConfirmButton
            v-if="page"
            :message="t('pages.confirmDelete', { title })"
            :disabled="remove.busy.value"
            data-test="delete"
            @confirm="onDelete"
          >
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="remove.message.value" class="error w-full" role="alert">{{ remove.message.value }}</p>
        </template>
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
        <Markdown :source="p.summary" :linked-news="p.linked_news" :cross-links="p.cross_links" />
      </section>
      <Markdown :source="p.body" :linked-news="p.linked_news" :cross-links="p.cross_links" data-test="body" />
      <Backlinks :backlinks="p.backlinks" :total="p.backlinks_total" />
      <VersionHistory :source="history">
        <template #rendered="{ version }">
          <Markdown v-if="version.summary" :source="version.summary" class="prose-sm" />
          <Markdown :source="version.body" />
        </template>
      </VersionHistory>
    </article>
  </LoadState>
</template>
