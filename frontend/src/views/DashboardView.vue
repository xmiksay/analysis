<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { StaleItem } from "@/api/types";
import AnalysisItem from "@/components/content/AnalysisItem.vue";
import Badge from "@/components/content/Badge.vue";
import LatestDigest from "@/components/digests/LatestDigest.vue";
import MarketsWidget from "@/components/markets/MarketsWidget.vue";
import NewsItem from "@/components/content/NewsItem.vue";
import { useAction } from "@/composables/useAction";
import { pagePath } from "@/content/links";
import { formatDate } from "@/format";
import { useDashboardStore } from "@/stores/dashboard";
import { useFeedsStore } from "@/stores/feeds";
import { useTopicsStore } from "@/stores/topics";
import { feedError } from "@/views/feeds/model";

const { t, locale } = useI18n();
const store = useDashboardStore();
const feeds = useFeedsStore();
const topics = useTopicsStore();
const { message, run } = useAction();

function staleLabel(s: StaleItem): string {
  const topic = topics.title(s.topic);
  return s.kind === "review" ? t("dashboard.staleReview", { topic }) : `${topic} / ${s.page}`;
}

onMounted(() => void run(() => Promise.all([store.load(), feeds.load(), topics.load()])));
</script>

<template>
  <section class="space-y-8">
    <h1 class="text-2xl font-bold">{{ t("nav.dashboard") }}</h1>
    <p v-if="message" data-test="error" class="error">{{ message }}</p>
    <div class="grid gap-8 lg:grid-cols-2">
      <MarketsWidget />
      <LatestDigest />
    </div>

    <div class="grid gap-8 lg:grid-cols-2">
      <section class="space-y-3" data-test="work-queue">
        <h2 class="text-lg font-semibold">{{ t("dashboard.workQueue") }}</h2>
        <p>
          <RouterLink to="/news?status=new&sort=published_asc" class="link" data-test="new-news">
            {{ t("dashboard.newNews", { n: store.queue?.new_news ?? 0 }) }}
          </RouterLink>
        </p>
        <ul v-if="store.untriaged.length" class="space-y-2">
          <li v-for="n in store.untriaged" :key="n.id"><NewsItem :item="n" compact /></li>
        </ul>
        <h3 class="font-semibold">{{ t("dashboard.stale") }}</h3>
        <ul v-if="store.queue?.stale.length" class="space-y-1 text-sm" data-test="stale">
          <li v-for="s in store.queue.stale" :key="`${s.topic}/${s.page ?? ''}`" class="flex flex-wrap items-baseline gap-2">
            <RouterLink :to="s.exists ? pagePath(s.topic, s.page) : `/topics/${s.topic}`" class="link">{{ staleLabel(s) }}</RouterLink>
            <Badge v-if="!s.exists" tone="amber">{{ t("dashboard.missing") }}</Badge>
            <span class="text-xs text-slate-500">{{ t("content.newerAnalyses", { n: s.newer_analyses }) }}</span>
          </li>
        </ul>
        <p v-else class="text-sm text-slate-500">{{ t("dashboard.noStale") }}</p>
      </section>

      <section class="space-y-3" data-test="feed-errors">
        <h2 class="text-lg font-semibold">{{ t("dashboard.feedErrors") }}</h2>
        <ul v-if="feeds.failing.length" class="space-y-2 text-sm">
          <li v-for="f in feeds.failing" :key="f.id">
            <RouterLink :to="`/news?feed=${f.id}`" class="link">{{ feeds.label(f) }}</RouterLink>
            <div class="error">{{ feedError(f.last_error ?? "", t) }}</div>
            <div class="text-xs text-slate-500">
              {{ t("dashboard.failures", { n: f.consecutive_failures }) }}
              <template v-if="f.last_error_at"> · {{ formatDate(f.last_error_at, locale) }}</template>
            </div>
          </li>
        </ul>
        <p v-else class="text-sm text-slate-500">{{ t("dashboard.noFeedErrors") }}</p>
      </section>

      <section class="space-y-3" data-test="recent-analyses">
        <h2 class="text-lg font-semibold">{{ t("dashboard.recentAnalyses") }}</h2>
        <ul v-if="store.analyses.length" class="space-y-3">
          <li v-for="a in store.analyses" :key="a.slug"><AnalysisItem :item="a" compact /></li>
        </ul>
        <p v-else class="text-sm text-slate-500">{{ t("analyses.none") }}</p>
        <RouterLink to="/analyses" class="link text-sm">{{ t("dashboard.allAnalyses") }}</RouterLink>
      </section>

      <section class="space-y-3" data-test="recent-news">
        <h2 class="text-lg font-semibold">{{ t("dashboard.recentNews") }}</h2>
        <ul v-if="store.news.length" class="space-y-3">
          <li v-for="n in store.news" :key="n.id"><NewsItem :item="n" compact /></li>
        </ul>
        <p v-else class="text-sm text-slate-500">{{ t("news.none") }}</p>
        <RouterLink to="/news" class="link text-sm">{{ t("dashboard.allNews") }}</RouterLink>
      </section>
    </div>
  </section>
</template>
