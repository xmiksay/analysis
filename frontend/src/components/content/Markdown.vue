<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import type { LinkedNews } from "@/api/types";
import { renderMarkdown } from "@/markdown/render";

/**
 * `images`: show the app's proxied images as images, only in a news article's text (docs/plan.md); `figures`: the
 * attachment whose extracted markdown this is (its detail, a PDF article): its figures show as images.
 */
const props = defineProps<{ source: string; linkedNews?: readonly LinkedNews[]; images?: boolean; figures?: string | null }>();
const { t } = useI18n();
const router = useRouter();

const html = computed(() =>
  renderMarkdown(props.source, {
    linkedNews: props.linkedNews,
    originalLabel: t("content.original"),
    images: props.images,
    figures: props.figures,
  }),
);

/** App links in the rendered text navigate in the SPA; modified clicks (new tab, …) stay the browser's. */
function onClick(event: MouseEvent) {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
    return;
  }
  const link = (event.target as Element | null)?.closest?.("a[data-internal]");
  const href = link?.getAttribute("href");
  if (!href) return;
  event.preventDefault();
  void router.push(href);
}
</script>

<template>
  <!-- eslint-disable-next-line vue/no-v-html -- renderMarkdown escapes raw HTML and allow-lists links -->
  <div class="markdown prose prose-slate max-w-none dark:prose-invert" @click="onClick" v-html="html"></div>
</template>
