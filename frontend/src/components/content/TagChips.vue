<script setup lang="ts">
import { computed, onMounted } from "vue";
import type { TagRef } from "@/api/types";
import { useTagsStore } from "@/stores/tags";

/** Tag objects, or slugs (list items) resolved through the tags store; a slug no tag has is skipped. */
const props = defineProps<{ tags: readonly (TagRef | string)[] }>();
const store = useTagsStore();

const refs = computed(() =>
  props.tags.flatMap((t) => {
    if (typeof t !== "string") return [t];
    const tag = store.bySlug.get(t);
    return tag ? [tag] : [];
  }),
);

onMounted(() => {
  if (props.tags.some((t) => typeof t === "string")) store.load().catch(() => undefined);
});
</script>

<template>
  <ul v-if="refs.length" class="flex flex-wrap gap-1" data-test="tags">
    <li
      v-for="tag in refs"
      :key="tag.slug"
      class="rounded-full px-2 text-xs leading-5 text-white"
      :style="{ backgroundColor: tag.color }"
      :title="tag.slug"
    >
      {{ tag.name }}
    </li>
  </ul>
</template>
