<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Backlinks from "@/components/content/Backlinks.vue";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import TagChips from "@/components/content/TagChips.vue";
import TopicLinks from "@/components/content/TopicLinks.vue";
import ShareActions from "@/components/shares/ShareActions.vue";
import { useAction } from "@/composables/useAction";
import { usePolling } from "@/composables/usePolling";
import { attachmentPath } from "@/content/attachments";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useFeedsStore } from "@/stores/feeds";
import { useNewsStore } from "@/stores/news";
import TriagePanel from "./TriagePanel.vue";

const props = defineProps<{ id: string }>();
const { t, locale } = useI18n();
const store = useNewsStore();
const feeds = useFeedsStore();
const context = useContextStore();
const router = useRouter();
const load = useAction();
const refetch = useAction();
const remove = useAction();
const triaging = ref(false);

const item = computed(() => (store.detail?.id === props.id ? store.detail : null));
const pending = computed(() => item.value?.article_status === "pending");
const feed = computed(() => (item.value?.feed_id ? feeds.byId.get(item.value.feed_id) : undefined));

// An article still being fetched: re-read the item every 3 s for up to 2 minutes, then offer a refresh.
const poll = usePolling(async () => {
  await store.loadDetail(props.id);
  return store.detail?.id === props.id && store.detail.article_status === "pending";
});

async function open(): Promise<void> {
  poll.stop();
  if (await load.run(() => store.loadDetail(props.id))) {
    if (pending.value) poll.start();
  }
}

/** The article is fetched again: the item turns `pending` and is polled like on opening. */
async function onRefetch(): Promise<void> {
  if (await refetch.run(() => store.refetch(props.id))) {
    if (pending.value) poll.start();
  }
}

/** A restored item's skipped article turns `pending`: polled like on opening. */
function onTriaged(): void {
  triaging.value = false;
  if (pending.value && !poll.active.value) poll.start();
}

async function onDelete(): Promise<void> {
  if (await remove.run(() => store.remove(props.id))) await router.push("/news");
}

const triageItem = computed(() => (item.value ? { ...item.value, tags: item.value.tags.map((tag) => tag.slug) } : null));

watch(
  () => props.id,
  () => {
    triaging.value = false;
    void open();
  },
  { immediate: true },
);
onMounted(() => feeds.load().catch(() => undefined));
</script>

<template>
  <LoadState :action="load" :ready="!!item">
    <article v-if="item" class="space-y-6">
      <DetailHeader :title="item.title">
        <template v-if="context.can('viewer')" #share>
          <ShareActions kind="news" :share-key="item.id" :title="item.title" />
        </template>
        <template v-if="context.can('editor')" #actions>
          <button type="button" class="btn" :aria-expanded="triaging" data-test="triage" @click="triaging = !triaging">
            {{ t("triage.open") }}
          </button>
          <RouterLink :to="`/news/${item.id}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <button type="button" class="btn" :disabled="refetch.busy.value" data-test="refetch" @click="onRefetch">
            {{ t("news.refetch") }}
          </button>
          <ConfirmButton :message="t('news.confirmDelete', { title: item.title })" :disabled="remove.busy.value" data-test="delete" @confirm="onDelete">
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="refetch.message.value || remove.message.value" class="error w-full" role="alert" data-test="action-error">
            {{ refetch.message.value || remove.message.value }}
          </p>
        </template>
        <a :href="item.url" target="_blank" rel="noopener noreferrer nofollow" class="link" data-test="url">
          {{ item.domain }} ↗
        </a>
        <span>{{ formatDate(item.published_at ?? item.created_at, locale) }}</span>
        <Badge :tone="TONES.newsStatus[item.status]" data-test="status">{{ t(`newsStatus.${item.status}`) }}</Badge>
        <RouterLink :to="{ path: '/news', query: { domain: item.domain } }" class="link" data-test="by-domain">
          {{ t("news.byDomain") }}
        </RouterLink>
        <RouterLink :to="`/sources/${item.domain}`" class="link" data-test="source">{{ t("news.sourceSettings") }}</RouterLink>
        <RouterLink v-if="feed" :to="{ path: '/news', query: { feed: feed.id } }" class="link" data-test="by-feed">
          {{ t("news.byFeed", { feed: feeds.label(feed) }) }}
        </RouterLink>
      </DetailHeader>

      <TriagePanel v-if="triaging && triageItem" :item="triageItem" @done="onTriaged" @cancel="triaging = false" />
      <div class="flex flex-wrap items-center gap-3">
        <TopicLinks :slugs="item.topics" />
        <TagChips :tags="item.tags" />
      </div>

      <section v-if="item.summary" class="space-y-2">
        <h2 class="text-lg font-semibold">{{ t("content.summary") }}</h2>
        <Markdown :source="item.summary" :linked-news="item.linked_news" :cross-links="item.cross_links" />
      </section>

      <section class="space-y-2" data-test="article">
        <div class="flex flex-wrap items-center gap-2">
          <h2 class="text-lg font-semibold">{{ t("news.article") }}</h2>
          <Badge :tone="TONES.articleStatus[item.article_status]" data-test="article-status">
            {{ t(`articleStatus.${item.article_status}`) }}
          </Badge>
          <span v-if="poll.active.value" class="text-xs text-slate-500" data-test="polling">{{ t("news.polling") }}</span>
          <button v-if="pending && poll.timedOut.value" type="button" class="btn" data-test="refresh" @click="open">
            {{ t("common.refresh") }}
          </button>
        </div>
        <p v-if="item.article_status === 'failed' && item.article_error" class="error">{{ item.article_error }}</p>
        <p v-if="item.article_source === 'pdf' && item.article_attachment" class="flex flex-wrap gap-3 text-sm" data-test="pdf-article">
          <span class="text-slate-500">{{ t("news.pdfArticle") }}</span>
          <RouterLink :to="attachmentPath(item.article_attachment)" class="link" data-test="pdf-attachment">{{ t("news.pdfAttachment") }}</RouterLink>
        </p>
        <Markdown
          v-if="item.article_markdown"
          :source="item.article_markdown"
          :linked-news="item.linked_news"
          :cross-links="item.cross_links"
          images
          :figures="item.article_attachment"
        />
        <p v-else-if="item.article_status === 'none'" class="text-sm text-slate-500">{{ t("news.noArticle") }}</p>
        <p v-else-if="item.article_status === 'skipped'" class="text-sm text-slate-500" data-test="skipped">
          {{ t("news.skippedArticle") }}
        </p>
      </section>

      <section v-if="item.analyses.length" class="space-y-2" data-test="analyses">
        <h2 class="text-lg font-semibold">{{ t("nav.analyses") }}</h2>
        <ul class="list-disc pl-5 text-sm">
          <li v-for="slug in item.analyses" :key="slug">
            <RouterLink :to="`/analyses/${slug}`" class="link">{{ slug }}</RouterLink>
          </li>
        </ul>
      </section>

      <Backlinks :backlinks="item.backlinks" :total="item.backlinks_total" />
    </article>
  </LoadState>
</template>
