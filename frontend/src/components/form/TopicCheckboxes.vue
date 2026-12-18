<script setup lang="ts">
import { computed, onMounted } from "vue";
import { useAction } from "@/composables/useAction";
import { flattenTree } from "@/content/tree";
import { useTopicsStore } from "@/stores/topics";

/** Topic slugs picked from the tree (checkboxes, indented by depth). */
const model = defineModel<string[]>({ required: true });
const store = useTopicsStore();
const { message, run } = useAction();
const rows = computed(() => flattenTree(store.tree));

function toggle(slug: string, on: boolean) {
  model.value = on ? [...model.value, slug] : model.value.filter((s) => s !== slug);
}

onMounted(() => void run(() => store.load()));
</script>

<template>
  <div class="max-h-60 overflow-y-auto rounded border border-slate-300 p-2 dark:border-slate-700" data-test="topic-checkboxes">
    <p v-if="message" class="error">{{ message }}</p>
    <label
      v-for="r in rows"
      :key="r.topic.id"
      class="flex items-center gap-2 py-0.5"
      :style="{ paddingLeft: `${r.depth * 1.25}rem` }"
    >
      <input
        type="checkbox"
        :checked="model.includes(r.topic.slug)"
        :data-test="`topic-check-${r.topic.slug}`"
        @change="toggle(r.topic.slug, ($event.target as HTMLInputElement).checked)"
      />
      {{ r.topic.title }}
    </label>
  </div>
</template>
