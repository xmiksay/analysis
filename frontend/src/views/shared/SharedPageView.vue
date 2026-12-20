<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import DetailHeader from "@/components/content/DetailHeader.vue";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useSharedStore } from "@/stores/shared";
import SharedLoad from "./SharedLoad.vue";

/** A followed space's overview page. Read-only. */
const props = defineProps<{ space: string; slug: string; page: string }>();
const { t, locale } = useI18n();
const store = useSharedStore();
const load = useAction();

const space = computed(() => props.space.toLowerCase());
const p = computed(() => {
  const c = store.page;
  return c && c.space.slug === space.value && c.topic === props.slug && c.slug === props.page ? c : null;
});

watch([space, () => props.slug, () => props.page], ([s, slug, page]) => void load.run(() => store.loadPage(s, slug, page)), {
  immediate: true,
});
</script>

<template>
  <SharedLoad :action="load" :ready="!!p">
    <article v-if="p" class="space-y-6">
      <DetailHeader :title="p.title">
        <RouterLink :to="`/@${space}/topics/${p.topic}`" class="link" data-test="topic">{{ p.topic_title }}</RouterLink>
        <span>{{ t("shared.updated", { at: formatDate(p.updated_at, locale) }) }}</span>
      </DetailHeader>
      <section v-if="p.summary" class="rounded bg-slate-100 p-4 dark:bg-slate-900" data-test="summary">
        <Markdown :source="p.summary" :shared="space" :cross-links="p.cross_links" />
      </section>
      <Markdown :source="p.body" :shared="space" :cross-links="p.cross_links" data-test="body" />
    </article>
  </SharedLoad>
</template>
