<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { FeedView } from "@/api/types";
import Badge from "@/components/content/Badge.vue";
import { formatDate } from "@/format";
import { feedError } from "./model";

/** A feed's state: URL, settings, last poll and last error (`too_many_images` explained). */
defineProps<{ feed: FeedView }>();
const { t, locale } = useI18n();
</script>

<template>
  <div class="min-w-0 flex-1 space-y-1">
    <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
      <span class="font-medium">{{ feed.title || feed.url }}</span>
      <Badge :tone="feed.enabled ? 'green' : 'slate'" data-test="feed-enabled">
        {{ feed.enabled ? t("feeds.on") : t("feeds.off") }}
      </Badge>
      <Badge>{{ t(`feedArticles.${feed.articles}`) }}</Badge>
    </div>
    <a :href="feed.url" target="_blank" rel="noopener noreferrer nofollow" class="link block truncate text-xs">{{ feed.url }}</a>
    <div class="flex flex-wrap gap-x-3 text-xs text-slate-500">
      <span>{{ t("feeds.every", { n: feed.poll_interval_minutes }) }}</span>
      <span data-test="feed-polled">
        {{ feed.last_polled_at ? t("feeds.lastPoll", { at: formatDate(feed.last_polled_at, locale) }) : t("feeds.neverPolled") }}
      </span>
      <span v-if="feed.enabled">{{ t("feeds.nextPoll", { at: formatDate(feed.next_poll_at, locale) }) }}</span>
      <RouterLink :to="{ path: '/news', query: { feed: feed.id } }" class="link" data-test="feed-news">{{ t("feeds.news") }}</RouterLink>
    </div>
    <p v-if="feed.last_error" class="error" data-test="feed-error">
      {{ feedError(feed.last_error, t) }}
      <span v-if="feed.last_error_at" class="text-xs">
        ({{ formatDate(feed.last_error_at, locale) }}{{ feed.consecutive_failures > 1 ? `, ${t("feeds.failures", { n: feed.consecutive_failures })}` : "" }})
      </span>
    </p>
  </div>
</template>
