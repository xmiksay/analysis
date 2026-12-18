<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { AnalysisSummary } from "@/api/types";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import Badge from "./Badge.vue";
import Markdown from "./Markdown.vue";
import TagChips from "./TagChips.vue";
import TopicLinks from "./TopicLinks.vue";

/** An analysis list row; `compact` drops the summary, topics and tags. */
defineProps<{ item: AnalysisSummary; compact?: boolean }>();
const { t, locale } = useI18n();
</script>

<template>
  <article class="space-y-1" :data-test="`analysis-${item.slug}`">
    <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
      <RouterLink :to="`/analyses/${item.slug}`" class="font-medium hover:underline">{{ item.title }}</RouterLink>
      <Badge v-if="item.status !== 'active'" :tone="TONES.analysisStatus[item.status]">
        {{ t(`analysisStatus.${item.status}`) }}
      </Badge>
      <Badge :tone="TONES.relevance[item.relevance]">{{ t(`relevance.${item.relevance}`) }}</Badge>
      <Badge :tone="TONES.impact[item.impact]">{{ t(`impact.${item.impact}`) }}</Badge>
    </div>
    <div class="text-xs text-slate-500">{{ formatDate(item.updated_at, locale) }}</div>
    <template v-if="!compact">
      <Markdown v-if="item.summary" :source="item.summary" class="prose-sm" />
      <div class="flex flex-wrap items-center gap-3">
        <TopicLinks :slugs="item.topics" />
        <TagChips :tags="item.tags" />
      </div>
    </template>
  </article>
</template>
