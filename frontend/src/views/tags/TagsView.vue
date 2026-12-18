<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Tag } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useTagsStore } from "@/stores/tags";
import TagForm from "./TagForm.vue";

/** The space's tags: everyone reads them, editors create, edit and delete. */
const { t } = useI18n();
const store = useTagsStore();
const context = useContextStore();
const load = useAction();
const remove = useAction();

/** The tag being edited, `"new"` while creating one, else null. */
const editing = ref<Tag | "new" | null>(null);
const done = ref("");

function onDone(tag: Tag) {
  done.value = tag.slug;
  editing.value = null;
}

async function onDelete(slug: string) {
  await remove.run(() => store.remove(slug));
}

onMounted(() => void load.run(() => store.load(true)));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.tags") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.tags.length }) }}</span>
      <button
        v-if="context.can('editor') && editing === null"
        type="button"
        class="btn ml-auto"
        data-test="new-tag"
        @click="editing = 'new'"
      >
        {{ t("tags.new") }}
      </button>
    </header>
    <TagForm v-if="editing === 'new'" @done="onDone" @cancel="editing = null" />
    <p v-if="load.message.value" class="error" data-test="error">{{ load.message.value }}</p>
    <p v-if="remove.message.value" class="error" role="alert">{{ remove.message.value }}</p>
    <ul v-if="store.tags.length" class="divide-y divide-slate-200 dark:divide-slate-800" data-test="tag-list">
      <li v-for="tag in store.tags" :key="tag.slug" class="space-y-2 py-3" :data-test="`tag-${tag.slug}`">
        <TagForm v-if="editing !== null && editing !== 'new' && editing.slug === tag.slug" :tag="tag" @done="onDone" @cancel="editing = null" />
        <div v-else class="flex flex-wrap items-start gap-3">
          <span class="rounded-full px-2 text-xs leading-5 text-white" :style="{ backgroundColor: tag.color }">{{ tag.name }}</span>
          <code class="text-xs text-slate-500">{{ tag.slug }}</code>
          <span v-if="done === tag.slug" class="text-xs text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</span>
          <Markdown v-if="tag.description" :source="tag.description" class="prose-sm order-last w-full" />
          <div v-if="context.can('editor')" class="ml-auto flex gap-2" data-test="tag-actions">
            <button type="button" class="btn" :disabled="editing !== null" data-test="edit" @click="editing = tag">
              {{ t("common.edit") }}
            </button>
            <ConfirmButton :message="t('tags.confirmDelete', { name: tag.name })" :disabled="remove.busy.value" data-test="delete" @confirm="onDelete(tag.slug)">
              {{ t("common.delete") }}
            </ConfirmButton>
          </div>
        </div>
      </li>
    </ul>
    <p v-else-if="!load.busy.value && !load.message.value" class="text-slate-500">{{ t("tags.none") }}</p>
  </section>
</template>
