<script setup lang="ts">
import { defineAsyncComponent, ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import Markdown from "@/components/content/Markdown.vue";

/**
 * A markdown text with three views of one `v-model` string: WYSIWYG (tiptap, the default), raw markdown and the
 * rendered preview. Each tab is mounted from the current string, so switching syncs both ways.
 */
const model = defineModel<string>({ required: true });
const props = withDefaults(defineProps<{ label: string; rows?: number; invalid?: boolean; disabled?: boolean }>(), {
  rows: 14,
  invalid: false,
  disabled: false,
});
const { t } = useI18n();

// Reading pages never load tiptap: only a form that shows this tab does.
const WysiwygEditor = defineAsyncComponent(() => import("./WysiwygEditor.vue"));

const TABS = ["wysiwyg", "raw", "preview"] as const;
type Tab = (typeof TABS)[number];
const tab = ref<Tab>("wysiwyg");
const id = useId();
</script>

<template>
  <div
    class="rounded border"
    :class="invalid ? 'border-red-500' : 'border-slate-300 dark:border-slate-700'"
    data-test="markdown-editor"
  >
    <div role="tablist" :aria-label="props.label" class="flex gap-1 border-b border-slate-200 px-1 pt-1 text-sm dark:border-slate-800">
      <button
        v-for="name in TABS"
        :id="`${id}-${name}`"
        :key="name"
        type="button"
        role="tab"
        :aria-selected="tab === name"
        :aria-controls="`${id}-panel`"
        class="rounded-t px-3 py-1"
        :class="tab === name ? 'bg-slate-200 font-semibold dark:bg-slate-800' : 'hover:bg-slate-100 dark:hover:bg-slate-900'"
        :data-test="`tab-${name}`"
        @click="tab = name"
      >
        {{ t(`editor.tabs.${name}`) }}
      </button>
    </div>
    <div :id="`${id}-panel`" role="tabpanel" :aria-labelledby="`${id}-${tab}`">
      <WysiwygEditor v-if="tab === 'wysiwyg'" v-model="model" :label="props.label" :disabled="props.disabled" />
      <textarea
        v-else-if="tab === 'raw'"
        v-model="model"
        :rows="props.rows"
        :aria-label="props.label"
        :disabled="props.disabled"
        class="block w-full resize-y bg-transparent p-3 font-mono text-sm focus:outline-none"
        spellcheck="false"
        data-test="raw"
      ></textarea>
      <div v-else class="min-h-48 p-3" data-test="preview">
        <Markdown v-if="model.trim()" :source="model" />
        <p v-else class="text-sm text-slate-500">{{ t("editor.empty") }}</p>
      </div>
    </div>
  </div>
</template>
