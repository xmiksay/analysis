<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { useTagsStore } from "@/stores/tags";

/** Tag slugs picked from the space's tags (toggle chips, stored order = order of picking). */
const model = defineModel<string[]>({ required: true });
const { t } = useI18n();
const store = useTagsStore();
const { message, run } = useAction();

function toggle(slug: string) {
  model.value = model.value.includes(slug) ? model.value.filter((s) => s !== slug) : [...model.value, slug];
}

onMounted(() => void run(() => store.load()));
</script>

<template>
  <div data-test="tag-select">
    <p v-if="message" class="error">{{ message }}</p>
    <ul v-else-if="store.tags.length" class="flex flex-wrap gap-1">
      <li v-for="tag in store.tags" :key="tag.slug">
        <button
          type="button"
          class="rounded-full border px-2 text-xs leading-5"
          :style="model.includes(tag.slug) ? { backgroundColor: tag.color, borderColor: tag.color, color: 'white' } : { borderColor: tag.color }"
          :aria-pressed="model.includes(tag.slug)"
          :title="tag.description || tag.slug"
          :data-test="`tag-${tag.slug}`"
          @click="toggle(tag.slug)"
        >
          {{ tag.name }}
        </button>
      </li>
    </ul>
    <p v-else class="text-xs text-slate-500">
      {{ t("tags.none") }} <RouterLink to="/tags" class="link">{{ t("nav.tags") }}</RouterLink>
    </p>
  </div>
</template>
