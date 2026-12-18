<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { PageSummary } from "@/api/types";
import { useAction } from "@/composables/useAction";
import { moveStep } from "@/forms/order";
import { usePagesStore } from "@/stores/pages";
import { useTopicsStore } from "@/stores/topics";

/** Up / down for one overview page among the topic's pages; the topic detail reloads after a move, failed or not. */
const props = defineProps<{ topic: string; pages: readonly PageSummary[]; page: string }>();
const { t } = useI18n();
const pagesStore = usePagesStore();
const topics = useTopicsStore();
const { busy, message, run } = useAction();

const placed = computed(() => props.pages.map((p) => ({ key: p.slug, position: p.position })));
const index = computed(() => placed.value.findIndex((p) => p.key === props.page));

async function step(dir: -1 | 1) {
  const changes = moveStep(placed.value, props.page, dir);
  await run(async () => {
    try {
      for (const c of changes) await pagesStore.setPosition(props.topic, c.key, c.position);
    } finally {
      // A failed write may follow successful ones: show what the server has now.
      await topics.loadDetail(props.topic).catch(() => undefined);
    }
  });
}
</script>

<template>
  <span class="inline-flex gap-1" :data-test="`order-${page}`">
    <button
      type="button"
      class="btn px-1.5 py-0 text-xs"
      :aria-label="t('forms.moveUp')"
      :title="t('forms.moveUp')"
      :disabled="busy || index <= 0"
      data-test="page-up"
      @click="step(-1)"
    >
      ↑
    </button>
    <button
      type="button"
      class="btn px-1.5 py-0 text-xs"
      :aria-label="t('forms.moveDown')"
      :title="t('forms.moveDown')"
      :disabled="busy || index >= placed.length - 1"
      data-test="page-down"
      @click="step(1)"
    >
      ↓
    </button>
    <span v-if="message" class="error" role="alert">{{ message }}</span>
  </span>
</template>
