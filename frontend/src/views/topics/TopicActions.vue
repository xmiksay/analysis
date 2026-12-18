<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import { useAction } from "@/composables/useAction";
import { siblingsOf } from "@/content/tree";
import { moveStep } from "@/forms/order";
import { useTopicsStore } from "@/stores/topics";

/** The editor's actions on a topic: edit, add a subtopic / page, edit the review, reorder, delete. */
const props = defineProps<{ slug: string; title: string; hasReview: boolean }>();
const { t } = useI18n();
const router = useRouter();
const store = useTopicsStore();
const move = useAction();
const remove = useAction();

const siblings = computed(() =>
  siblingsOf(store.tree, props.slug).map((n) => ({ key: n.topic.slug, position: n.topic.position })),
);
const index = computed(() => siblings.value.findIndex((s) => s.key === props.slug));

/** One position write per sibling whose place changes, then the tree reloads once, also after a failed write. */
async function step(dir: -1 | 1) {
  const changes = moveStep(siblings.value, props.slug, dir);
  await move.run(async () => {
    try {
      for (const c of changes) await store.setPosition(c.key, c.position);
    } finally {
      await store.load(true).catch(() => undefined);
    }
  });
}

async function onDelete() {
  if (await remove.run(() => store.remove(props.slug))) await router.push("/");
}
</script>

<template>
  <div class="flex flex-wrap items-center justify-end gap-2" data-test="topic-actions">
    <RouterLink :to="`/topics/${slug}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
    <RouterLink :to="{ path: '/new/topic', query: { parent: slug } }" class="btn" data-test="new-subtopic">
      {{ t("topics.newSubtopic") }}
    </RouterLink>
    <RouterLink :to="`/topics/${slug}/new-page`" class="btn" data-test="new-page">{{ t("topics.newPage") }}</RouterLink>
    <RouterLink :to="`/topics/${slug}/review/edit`" class="btn" data-test="edit-review">
      {{ hasReview ? t("topics.editReview") : t("topics.writeReview") }}
    </RouterLink>
    <button
      type="button"
      class="btn"
      :title="t('forms.moveUp')"
      :aria-label="t('forms.moveUp')"
      :disabled="move.busy.value || index <= 0"
      data-test="move-up"
      @click="step(-1)"
    >
      ↑
    </button>
    <button
      type="button"
      class="btn"
      :title="t('forms.moveDown')"
      :aria-label="t('forms.moveDown')"
      :disabled="move.busy.value || index < 0 || index >= siblings.length - 1"
      data-test="move-down"
      @click="step(1)"
    >
      ↓
    </button>
    <ConfirmButton :message="t('topics.confirmDelete', { title })" :disabled="remove.busy.value" data-test="delete" @confirm="onDelete">
      {{ t("common.delete") }}
    </ConfirmButton>
    <p v-if="move.message.value || remove.message.value" class="error w-full text-right" role="alert" data-test="action-error">
      {{ remove.message.value || move.message.value }}
    </p>
  </div>
</template>
