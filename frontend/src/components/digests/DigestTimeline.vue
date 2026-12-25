<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { CrossLink } from "@/api/types";
import Markdown from "@/components/content/Markdown.vue";
import { digestDays } from "@/content/digests";
import { digestPath } from "@/content/links";
import { formatDay, formatTime } from "@/format";

type Item = { run: string; title: string; summary: string; cross_links?: CrossLink[] };

/** Digests by the local day of their run (newest first): time, title link, summary. `shared`: a followed space's. */
const props = defineProps<{ items: readonly Item[]; shared?: string }>();
const { locale } = useI18n();

const days = computed(() => digestDays(props.items));
const path = (run: string) => (props.shared ? `/@${props.shared}${digestPath(run)}` : digestPath(run));
</script>

<template>
  <ol class="space-y-6" data-test="timeline">
    <li v-for="d in days" :key="d.day" class="space-y-3" :data-test="`day-${d.day}`">
      <h2 class="sticky top-0 bg-slate-50 py-1 text-sm font-semibold text-slate-500 dark:bg-slate-950">
        {{ formatDay(d.items[0]!.run, locale) }}
      </h2>
      <ul class="space-y-4 border-l-2 border-slate-200 pl-4 dark:border-slate-800">
        <li v-for="item in d.items" :key="item.run" class="space-y-1" :data-test="`digest-${item.run}`">
          <div class="flex flex-wrap items-baseline gap-x-3">
            <time :datetime="item.run" class="text-xs text-slate-500 tabular-nums" data-test="time">{{ formatTime(item.run, locale) }}</time>
            <RouterLink :to="path(item.run)" class="font-medium hover:underline" data-test="title">{{ item.title }}</RouterLink>
          </div>
          <Markdown v-if="item.summary" :source="item.summary" :shared="shared" :cross-links="item.cross_links" class="prose-sm" data-test="summary" />
        </li>
      </ul>
    </li>
  </ol>
</template>
