<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import Backlinks from "@/components/content/Backlinks.vue";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import TagChips from "@/components/content/TagChips.vue";
import TopicLinks from "@/components/content/TopicLinks.vue";
import { useAction } from "@/composables/useAction";
import { pagePath, topicPath } from "@/content/links";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useTopicsStore } from "@/stores/topics";
import PageOrder from "./PageOrder.vue";
import TopicActions from "./TopicActions.vue";
import TopicSeries from "./TopicSeries.vue";

const props = defineProps<{ slug: string }>();
const { t, locale } = useI18n();
const store = useTopicsStore();
const load = useAction();
const context = useContextStore();

const d = computed(() => (store.detail?.topic.slug === props.slug ? store.detail : null));

watch(() => props.slug, (slug) => void load.run(() => store.loadDetail(slug)), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!d">
    <article v-if="d" class="space-y-6">
      <DetailHeader :title="d.topic.title">
        <template v-if="context.can('editor')" #actions>
          <TopicActions :slug="slug" :title="d.topic.title" :has-review="d.review.exists" />
        </template>
        <span v-if="d.topic.parent">
          {{ t("topics.parent") }}
          <RouterLink :to="topicPath(d.topic.parent)" class="link">{{ store.title(d.topic.parent) }}</RouterLink>
        </span>
        <RouterLink :to="{ path: '/analyses', query: { topic: slug } }" class="link" data-test="topic-analyses">
          {{ t("nav.analyses") }}
        </RouterLink>
        <RouterLink :to="{ path: '/news', query: { topic: slug } }" class="link">{{ t("nav.news") }}</RouterLink>
      </DetailHeader>
      <TagChips :tags="d.topic.tags" />
      <Markdown v-if="d.topic.description" :source="d.topic.description" :cross-links="d.cross_links" data-test="description" />

      <section v-if="d.children.length" class="space-y-2" data-test="children">
        <h2 class="text-lg font-semibold">{{ t("topics.children") }}</h2>
        <TopicLinks :slugs="d.children" />
      </section>

      <section class="space-y-3" data-test="review">
        <h2 class="text-lg font-semibold">{{ t("topics.review") }}</h2>
        <div class="flex flex-wrap items-center gap-2 text-sm">
          <RouterLink v-if="d.review.exists" :to="pagePath(slug)" class="link" data-test="review-link">
            {{ t("topics.openReview") }}
          </RouterLink>
          <span v-else class="text-slate-500">{{ t("topics.noReview") }}</span>
          <Badge v-if="d.review.stale" tone="amber" data-test="review-stale">
            {{ t("content.stale", { n: d.review.newer_analyses }) }}
          </Badge>
          <span v-if="d.review.updated_at" class="text-xs text-slate-500">{{ formatDate(d.review.updated_at, locale) }}</span>
        </div>
        <Markdown v-if="d.review.summary" :source="d.review.summary" class="prose-sm" />
        <TagChips :tags="d.review.tags" />
      </section>

      <section class="space-y-3" data-test="pages">
        <h2 class="text-lg font-semibold">{{ t("topics.pages") }}</h2>
        <ul v-if="d.pages.length" class="divide-y divide-slate-200 dark:divide-slate-800">
          <li v-for="p in d.pages" :key="p.slug" class="space-y-1 py-3" :data-test="`page-${p.slug}`">
            <div class="flex flex-wrap items-baseline gap-2">
              <PageOrder v-if="context.can('editor')" :topic="slug" :pages="d.pages" :page="p.slug" />
              <RouterLink :to="pagePath(slug, p.slug)" class="font-medium hover:underline">{{ p.title }}</RouterLink>
              <Badge v-if="p.stale" tone="amber" data-test="stale">{{ t("content.stale", { n: p.newer_analyses }) }}</Badge>
              <span class="text-xs text-slate-500">{{ formatDate(p.updated_at, locale) }}</span>
            </div>
            <Markdown v-if="p.summary" :source="p.summary" class="prose-sm" />
            <TagChips :tags="p.tags" />
          </li>
        </ul>
        <p v-else class="text-sm text-slate-500">{{ t("topics.noPages") }}</p>
      </section>

      <TopicSeries :topic="slug" :series="d.series" />

      <Backlinks :backlinks="d.backlinks" :total="d.backlinks_total" />
    </article>
  </LoadState>
</template>
