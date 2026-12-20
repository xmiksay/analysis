<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { sharedTopicRows } from "@/content/tree";
import { useSharedStore } from "@/stores/shared";

/** A followed space's start: its topic tree (the frame loaded it). */
const props = defineProps<{ space: string }>();
const { t } = useI18n();
const store = useSharedStore();

const rows = computed(() => sharedTopicRows(store.tree?.items ?? []));
const base = computed(() => `/@${props.space.toLowerCase()}`);
</script>

<template>
  <section class="space-y-3">
    <h1 class="text-2xl font-bold">{{ t("shared.topics") }}</h1>
    <ul v-if="rows.length" class="space-y-1" data-test="shared-topics">
      <li v-for="r in rows" :key="r.topic.slug" :style="{ paddingLeft: `${r.depth * 1.25}rem` }">
        <RouterLink :to="`${base}/topics/${r.topic.slug}`" class="link">{{ r.topic.title }}</RouterLink>
      </li>
    </ul>
    <p v-else class="text-slate-500">{{ t("shared.noTopics") }}</p>
  </section>
</template>
