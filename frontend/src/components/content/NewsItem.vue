<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { NewsSummary } from "@/api/types";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import Badge from "./Badge.vue";
import Markdown from "./Markdown.vue";
import TagChips from "./TagChips.vue";
import TopicLinks from "./TopicLinks.vue";

/** A news list row; `compact` drops the summary, topics and tags. */
defineProps<{ item: NewsSummary; compact?: boolean }>();
const { t, locale } = useI18n();
</script>

<template>
  <article class="space-y-1" :data-test="`news-${item.id}`">
    <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
      <RouterLink :to="`/news/${item.id}`" class="font-medium hover:underline">{{ item.title }}</RouterLink>
      <Badge :tone="TONES.newsStatus[item.status]">{{ t(`newsStatus.${item.status}`) }}</Badge>
      <Badge v-if="item.article_status === 'pending' || item.article_status === 'failed'" :tone="TONES.articleStatus[item.article_status]">
        {{ t(`articleStatus.${item.article_status}`) }}
      </Badge>
    </div>
    <div class="flex flex-wrap gap-x-3 text-xs text-slate-500">
      <span>{{ item.domain }}</span>
      <span>{{ formatDate(item.published_at ?? item.created_at, locale) }}</span>
    </div>
    <template v-if="!compact">
      <Markdown v-if="item.summary" :source="item.summary" class="prose-sm line-clamp-4" />
      <div class="flex flex-wrap items-center gap-3">
        <TopicLinks :slugs="item.topics" />
        <TagChips :tags="item.tags" />
      </div>
    </template>
  </article>
</template>
