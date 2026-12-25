<script setup lang="ts">
import { useI18n } from "vue-i18n";
import Markdown from "@/components/content/Markdown.vue";
import MarketsTable from "@/components/markets/MarketsTable.vue";
import type { DigestContentData } from "@/content/digests";
import { formatDate } from "@/format";
import DigestLinks from "./DigestLinks.vue";

/** A digest's text, its frozen markets table (as of its write) and its links. `shared`: a followed space's digest. */
defineProps<{ digest: DigestContentData; shared?: string }>();
const { t, locale } = useI18n();
</script>

<template>
  <section v-if="digest.summary" class="rounded bg-slate-100 p-4 dark:bg-slate-900" data-test="summary">
    <Markdown :source="digest.summary" :linked-news="digest.linked_news" :shared="shared" :cross-links="digest.cross_links" />
  </section>
  <Markdown :source="digest.body" :linked-news="digest.linked_news" :shared="shared" :cross-links="digest.cross_links" data-test="body" />

  <section v-if="digest.markets.rows.length" class="space-y-2" data-test="digest-markets">
    <header class="flex flex-wrap items-baseline gap-3">
      <h2 class="text-lg font-semibold">{{ t("markets.title") }}</h2>
      <span class="text-sm text-slate-500" data-test="as-of">{{ t("markets.asOf", { at: formatDate(digest.markets.as_of, locale) }) }}</span>
    </header>
    <div class="overflow-x-auto"><MarketsTable :rows="digest.markets.rows" :plain="!!shared" /></div>
  </section>

  <DigestLinks :pages="digest.pages" :analyses="digest.analyses" :series="digest.series" :shared="shared" />
</template>
