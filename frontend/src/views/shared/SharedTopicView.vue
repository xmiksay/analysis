<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import DetailHeader from "@/components/content/DetailHeader.vue";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useSharedStore } from "@/stores/shared";
import SharedLoad from "./SharedLoad.vue";

/** A followed space's topic: description, subtopics, overview pages. Read-only. */
const props = defineProps<{ space: string; slug: string }>();
const { t, locale } = useI18n();
const store = useSharedStore();
const load = useAction();

const space = computed(() => props.space.toLowerCase());
const base = computed(() => `/@${space.value}`);
const d = computed(() => (store.topic?.space.slug === space.value && store.topic.topic.slug === props.slug ? store.topic : null));

watch([space, () => props.slug], ([s, slug]) => void load.run(() => store.loadTopic(s, slug)), { immediate: true });
</script>

<template>
  <SharedLoad :action="load" :ready="!!d">
    <article v-if="d" class="space-y-6">
      <DetailHeader :title="d.topic.title">
        <span v-if="d.topic.parent">
          {{ t("topics.parent") }}
          <RouterLink :to="`${base}/topics/${d.topic.parent}`" class="link">{{ store.title(d.topic.parent) }}</RouterLink>
        </span>
        <RouterLink :to="{ path: `${base}/analyses`, query: { topic: slug } }" class="link" data-test="topic-analyses">
          {{ t("shared.analyses") }}
        </RouterLink>
        <span>{{ t("shared.updated", { at: formatDate(d.updated_at, locale) }) }}</span>
      </DetailHeader>
      <Markdown v-if="d.description" :source="d.description" :shared="space" :cross-links="d.cross_links" data-test="description" />

      <section v-if="d.children.length" class="space-y-2" data-test="children">
        <h2 class="text-lg font-semibold">{{ t("shared.children") }}</h2>
        <ul class="flex flex-wrap gap-x-3 text-sm">
          <li v-for="c in d.children" :key="c">
            <RouterLink :to="`${base}/topics/${c}`" class="link">{{ store.title(c) }}</RouterLink>
          </li>
        </ul>
      </section>

      <section class="space-y-3" data-test="pages">
        <h2 class="text-lg font-semibold">{{ t("shared.pages") }}</h2>
        <ul v-if="d.pages.length" class="divide-y divide-slate-200 dark:divide-slate-800">
          <li v-for="p in d.pages" :key="p.slug" class="space-y-1 py-3" :data-test="`page-${p.slug}`">
            <div class="flex flex-wrap items-baseline gap-2">
              <RouterLink :to="`${base}/topics/${slug}/overview/${p.slug}`" class="font-medium hover:underline">{{ p.title }}</RouterLink>
              <span class="text-xs text-slate-500">{{ formatDate(p.updated_at, locale) }}</span>
            </div>
            <Markdown v-if="p.summary" :source="p.summary" :shared="space" :cross-links="d.cross_links" class="prose-sm" />
          </li>
        </ul>
        <p v-else class="text-sm text-slate-500">{{ t("shared.noPages") }}</p>
      </section>
    </article>
  </SharedLoad>
</template>
