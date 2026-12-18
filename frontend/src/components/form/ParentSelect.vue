<script setup lang="ts">
import { computed, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { flattenTree, subtreeSlugs } from "@/content/tree";
import { useTopicsStore } from "@/stores/topics";

/** The parent topic's slug ("" = a root topic); `self` and its subtree are not offered (that would be a cycle). */
const model = defineModel<string>({ required: true });
const props = defineProps<{ self?: string }>();
const { t } = useI18n();
const store = useTopicsStore();

const options = computed(() => {
  const excluded = props.self ? subtreeSlugs(store.tree, props.self) : new Set<string>();
  return flattenTree(store.tree).filter((r) => !excluded.has(r.topic.slug));
});

/** Native options cannot be styled: no-break spaces show the depth. */
const indent = (depth: number) => "\u00a0\u00a0".repeat(depth);

onMounted(() => store.load().catch(() => undefined));
</script>

<template>
  <select v-model="model" class="input" data-test="parent">
    <option value="">{{ t("topics.root") }}</option>
    <option v-for="r in options" :key="r.topic.id" :value="r.topic.slug">
      {{ indent(r.depth) }}{{ r.topic.title }}
    </option>
  </select>
</template>
