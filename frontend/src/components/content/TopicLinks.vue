<script setup lang="ts">
import { onMounted } from "vue";
import { topicPath } from "@/content/links";
import { useTopicsStore } from "@/stores/topics";

/** Topic slugs as links named by the topics' titles. */
const props = defineProps<{ slugs: readonly string[] }>();
const store = useTopicsStore();

onMounted(() => {
  if (props.slugs.length) store.load().catch(() => undefined);
});
</script>

<template>
  <ul v-if="slugs.length" class="flex flex-wrap gap-x-2 text-sm" data-test="topics">
    <li v-for="slug in slugs" :key="slug">
      <RouterLink :to="topicPath(slug)" class="link">{{ store.title(slug) }}</RouterLink>
    </li>
  </ul>
</template>
