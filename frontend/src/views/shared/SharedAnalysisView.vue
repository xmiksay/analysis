<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import { useSharedStore } from "@/stores/shared";
import SharedLoad from "./SharedLoad.vue";

/** A followed space's analysis (active or superseded; a retracted one is not shared). Read-only. */
const props = defineProps<{ space: string; slug: string }>();
const { t, locale } = useI18n();
const store = useSharedStore();
const load = useAction();

const space = computed(() => props.space.toLowerCase());
const base = computed(() => `/@${space.value}`);
const a = computed(() => (store.analysis?.space.slug === space.value && store.analysis.slug === props.slug ? store.analysis : null));

watch([space, () => props.slug], ([s, slug]) => void load.run(() => store.loadAnalysis(s, slug)), { immediate: true });
</script>

<template>
  <SharedLoad :action="load" :ready="!!a">
    <article v-if="a" class="space-y-6">
      <div
        v-if="a.status === 'superseded'"
        class="rounded border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900 dark:border-amber-800 dark:bg-amber-950 dark:text-amber-200"
        role="note"
        data-test="superseded-banner"
      >
        {{ t("shared.supersededBanner") }}
        <template v-if="a.superseded_by.length">
          {{ t("shared.supersededBy") }}
          <template v-for="(s, i) in a.superseded_by" :key="s">
            <template v-if="i">, </template>
            <RouterLink :to="`${base}/analyses/${s}`" class="link">{{ s }}</RouterLink>
          </template>
        </template>
      </div>
      <DetailHeader :title="a.title">
        <Badge :tone="TONES.analysisStatus[a.status]" data-test="status">{{ t(`analysisStatus.${a.status}`) }}</Badge>
        <span>{{ t("analyses.relevance") }} <Badge :tone="TONES.relevance[a.relevance]">{{ t(`relevance.${a.relevance}`) }}</Badge></span>
        <span>{{ t("analyses.impact") }} <Badge :tone="TONES.impact[a.impact]">{{ t(`impact.${a.impact}`) }}</Badge></span>
        <span>{{ t("analyses.confidence") }} <Badge>{{ t(`confidence.${a.confidence}`) }}</Badge></span>
        <span>{{ t("content.updated", { at: formatDate(a.updated_at, locale) }) }}</span>
      </DetailHeader>

      <div class="space-y-2 text-sm">
        <ul v-if="a.topics.length" class="flex flex-wrap gap-x-2" data-test="topics">
          <li v-for="s in a.topics" :key="s">
            <RouterLink :to="`${base}/topics/${s}`" class="link">{{ store.title(s) }}</RouterLink>
          </li>
        </ul>
        <p v-if="a.keywords.length" class="text-slate-500" data-test="keywords">{{ t("analyses.keywords") }}: {{ a.keywords.join(", ") }}</p>
        <p v-if="a.supersedes" data-test="supersedes">
          {{ t("analyses.supersedes") }}
          <RouterLink :to="`${base}/analyses/${a.supersedes}`" class="link">{{ a.supersedes }}</RouterLink>
        </p>
      </div>

      <section v-if="a.summary" class="rounded bg-slate-100 p-4 dark:bg-slate-900" data-test="summary">
        <Markdown :source="a.summary" :shared="space" :cross-links="a.cross_links" />
      </section>
      <Markdown :source="a.body" :shared="space" :cross-links="a.cross_links" data-test="body" />

      <section v-if="a.sources.length" class="space-y-2" data-test="sources">
        <h2 class="text-lg font-semibold">{{ t("analyses.sources") }}</h2>
        <ol class="list-decimal space-y-1 pl-5 text-sm">
          <li v-for="(s, i) in a.sources" :key="i">
            <a :href="s.url" target="_blank" rel="noopener noreferrer nofollow" class="link">{{ s.title || s.url }}</a>
            <span class="ml-2 text-xs text-slate-500">{{ s.domain }}</span>
            <span v-if="s.published_at" class="ml-2 text-xs text-slate-500">{{ formatDate(s.published_at, locale) }}</span>
          </li>
        </ol>
      </section>

      <section v-if="a.news.length" class="space-y-2" data-test="news">
        <h2 class="text-lg font-semibold">{{ t("analyses.news") }}</h2>
        <ul class="list-disc space-y-1 pl-5 text-sm">
          <li v-for="(n, i) in a.news" :key="i">
            <a :href="n.url" target="_blank" rel="noopener noreferrer nofollow" class="link">{{ n.title || n.url }}</a>
          </li>
        </ul>
      </section>
    </article>
  </SharedLoad>
</template>
