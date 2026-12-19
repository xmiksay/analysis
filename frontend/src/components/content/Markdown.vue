<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { LinkedNews } from "@/api/types";
import { useInternalLinks } from "@/composables/useInternalLinks";
import { hydrateBlocks } from "@/markdown/blocks";
import { renderMarkdown } from "@/markdown/render";
import { useBlockLabels } from "@/markdown/useBlockLabels";

/**
 * `images`: show the app's proxied images as images, only in a news article's text (docs/plan.md); `figures`: the
 * attachment whose extracted markdown this is (its detail, a PDF article): its figures show as images.
 */
const props = defineProps<{ source: string; linkedNews?: readonly LinkedNews[]; images?: boolean; figures?: string | null }>();
const { t } = useI18n();

const html = computed(() =>
  renderMarkdown(props.source, {
    linkedNews: props.linkedNews,
    originalLabel: t("content.original"),
    images: props.images,
    figures: props.figures,
  }),
);

/** Chart and mermaid blocks are drawn into the rendered HTML (it holds placeholders), again after each re-render. */
const root = ref<HTMLElement | null>(null);
const labels = useBlockLabels();
let release = () => {};
/** The new blocks subscribe before the old ones let go: a block kept across a re-render keeps its request. */
function hydrate() {
  const old = release;
  release = root.value ? hydrateBlocks(root.value, labels()) : () => {};
  old();
}
onMounted(hydrate);
watch(html, hydrate, { flush: "post" });
onBeforeUnmount(() => release());

const onClick = useInternalLinks();
</script>

<template>
  <!-- eslint-disable-next-line vue/no-v-html -- renderMarkdown escapes raw HTML and allow-lists links -->
  <div ref="root" class="markdown prose prose-slate max-w-none dark:prose-invert" @click="onClick" v-html="html"></div>
</template>
