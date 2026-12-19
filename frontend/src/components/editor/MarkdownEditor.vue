<script setup lang="ts">
import type { Editor } from "@tiptap/core";
import { defineAsyncComponent, nextTick, ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import AttachmentPicker from "@/components/attachments/AttachmentPicker.vue";
import Markdown from "@/components/content/Markdown.vue";
import { attachmentLink, attachmentPath } from "@/content/attachments";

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

const picking = ref(false);
const opener = ref<HTMLButtonElement | null>(null);
const raw = ref<HTMLTextAreaElement | null>(null);
/** The WYSIWYG tab's component (its exposed `editor`); a ref on the async wrapper reaches the loaded component. */
const wysiwyg = ref<{ editor?: Editor } | null>(null);

/** The picker closed without a pick: the focus goes back to the button that opened it. */
async function closePicker() {
  picking.value = false;
  await nextTick();
  opener.value?.focus();
}

/**
 * Inserts a link to the picked attachment at the cursor (replacing a selection) of the open tab. In a WYSIWYG code
 * block, where a link cannot be (it would stay literal text), it goes in as a paragraph right after the block.
 */
async function insertAttachment({ id: attachmentId, title }: { id: string; title: string }) {
  picking.value = false;
  if (tab.value === "raw" && raw.value) {
    const el = raw.value;
    const link = attachmentLink(title, attachmentId);
    const [start, end] = [el.selectionStart, el.selectionEnd];
    model.value = model.value.slice(0, start) + link + model.value.slice(end);
    await nextTick();
    el.focus();
    el.setSelectionRange(start + link.length, start + link.length);
  } else if (tab.value === "wysiwyg") {
    const editor = wysiwyg.value?.editor;
    if (!editor) return;
    const link = { type: "text", text: title || attachmentId, marks: [{ type: "link", attrs: { href: attachmentPath(attachmentId) } }] };
    if (editor.isActive("codeBlock")) {
      editor.chain().focus().insertContentAt(editor.state.selection.$from.after(), { type: "paragraph", content: [link] }).run();
    } else {
      editor.chain().focus().insertContent(link).run();
    }
  }
}
</script>

<template>
  <div
    class="rounded border"
    :class="invalid ? 'border-red-500' : 'border-slate-300 dark:border-slate-700'"
    data-test="markdown-editor"
  >
    <div class="flex items-end gap-1 border-b border-slate-200 px-1 pt-1 text-sm dark:border-slate-800">
      <div role="tablist" :aria-label="props.label" class="flex flex-1 gap-1">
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
      <button
        v-if="tab !== 'preview'"
        ref="opener"
        type="button"
        class="mb-1 rounded px-2 py-0.5 text-xs hover:bg-slate-100 dark:hover:bg-slate-900"
        :aria-expanded="picking"
        :disabled="props.disabled"
        data-test="insert-attachment"
        @click="picking = !picking"
      >
        {{ t("editor.attachment") }}
      </button>
    </div>
    <AttachmentPicker v-if="picking && tab !== 'preview'" @pick="insertAttachment" @close="closePicker" />
    <div :id="`${id}-panel`" role="tabpanel" :aria-labelledby="`${id}-${tab}`">
      <WysiwygEditor v-if="tab === 'wysiwyg'" ref="wysiwyg" v-model="model" :label="props.label" :disabled="props.disabled" />
      <textarea
        v-else-if="tab === 'raw'"
        ref="raw"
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
