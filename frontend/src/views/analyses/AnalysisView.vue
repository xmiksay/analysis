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
import TopicLinks from "@/components/content/TopicLinks.vue";
import ShareActions from "@/components/shares/ShareActions.vue";
import { useAction } from "@/composables/useAction";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import { useAnalysesStore } from "@/stores/analyses";
import { useContextStore } from "@/stores/context";

const props = defineProps<{ slug: string }>();
const { t, locale } = useI18n();
const store = useAnalysesStore();
const load = useAction();
const remove = useAction();
const context = useContextStore();
const router = useRouter();

async function onDelete() {
  if (await remove.run(() => store.remove(props.slug))) await router.push("/analyses");
}

const a = computed(() => (store.detail?.slug === props.slug ? store.detail : null));

watch(() => props.slug, (slug) => void load.run(() => store.loadDetail(slug)), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!a">
    <article v-if="a" class="space-y-6">
      <DetailHeader :title="a.title">
        <template v-if="context.can('viewer')" #share>
          <ShareActions kind="analysis" :share-key="a.slug" :title="a.title" />
        </template>
        <template v-if="context.can('editor')" #actions>
          <RouterLink :to="`/analyses/${slug}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <ConfirmButton
            :message="t('analyses.confirmDelete', { title: a.title })"
            :disabled="remove.busy.value"
            data-test="delete"
            @confirm="onDelete"
          >
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="remove.message.value" class="error w-full" role="alert">{{ remove.message.value }}</p>
        </template>
        <Badge :tone="TONES.analysisStatus[a.status]" data-test="status">{{ t(`analysisStatus.${a.status}`) }}</Badge>
        <span>{{ t("analyses.relevance") }} <Badge :tone="TONES.relevance[a.relevance]">{{ t(`relevance.${a.relevance}`) }}</Badge></span>
        <span>{{ t("analyses.impact") }} <Badge :tone="TONES.impact[a.impact]">{{ t(`impact.${a.impact}`) }}</Badge></span>
        <span>{{ t("analyses.confidence") }} <Badge>{{ t(`confidence.${a.confidence}`) }}</Badge></span>
        <span>{{ t("content.updated", { at: formatDate(a.updated_at, locale) }) }}</span>
      </DetailHeader>

      <div class="space-y-2 text-sm">
        <TopicLinks :slugs="a.topics" />
        <TagChips :tags="a.tags" />
        <p v-if="a.keywords.length" class="text-slate-500" data-test="keywords">
          {{ t("analyses.keywords") }}: {{ a.keywords.join(", ") }}
        </p>
        <p v-if="a.supersedes" data-test="supersedes">
          {{ t("analyses.supersedes") }}
          <RouterLink :to="`/analyses/${a.supersedes}`" class="link">{{ a.supersedes }}</RouterLink>
        </p>
        <p v-if="a.superseded_by.length" data-test="superseded-by">
          {{ t("analyses.supersededBy") }}
          <template v-for="(s, i) in a.superseded_by" :key="s">
            <template v-if="i">, </template>
            <RouterLink :to="`/analyses/${s}`" class="link">{{ s }}</RouterLink>
          </template>
        </p>
      </div>

      <section v-if="a.summary" class="rounded bg-slate-100 p-4 dark:bg-slate-900" data-test="summary">
        <Markdown :source="a.summary" :linked-news="a.linked_news" :cross-links="a.cross_links" />
      </section>

      <Markdown :source="a.body" :linked-news="a.linked_news" :cross-links="a.cross_links" data-test="body" />

      <section v-if="a.sources.length" class="space-y-2" data-test="sources">
        <h2 class="text-lg font-semibold">{{ t("analyses.sources") }}</h2>
        <ol class="list-decimal space-y-1 pl-5 text-sm">
          <li v-for="(s, i) in a.sources" :key="i">
            <a :href="s.url" target="_blank" rel="noopener noreferrer nofollow" class="link">{{ s.title || s.url }}</a>
            <RouterLink :to="`/sources/${s.domain}`" class="ml-2 text-xs text-slate-500 hover:underline" data-test="source-domain">{{ s.domain }}</RouterLink>
            <Badge class="ml-2" :tone="TONES.sourceRelevance[s.relevance]" data-test="source-relevance">
              {{ t(`sourceRelevance.${s.relevance}`) }}
            </Badge>
            <span v-if="s.published_at" class="ml-2 text-xs text-slate-500">{{ formatDate(s.published_at, locale) }}</span>
          </li>
        </ol>
      </section>

      <section v-if="a.news.length" class="space-y-2" data-test="news">
        <h2 class="text-lg font-semibold">{{ t("analyses.news") }}</h2>
        <ul class="list-disc space-y-1 pl-5 text-sm">
          <li v-for="n in a.news" :key="n.id">
            <RouterLink :to="`/news/${n.id}`" class="link">{{ n.title }}</RouterLink>
          </li>
        </ul>
      </section>

      <Backlinks :backlinks="a.backlinks" :total="a.backlinks_total" />
    </article>
  </LoadState>
</template>
