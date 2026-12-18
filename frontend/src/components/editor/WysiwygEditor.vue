<script setup lang="ts">
import { EditorContent, useEditor } from "@tiptap/vue-3";
import { watch } from "vue";
import EditorToolbar from "./EditorToolbar.vue";
import { editorExtensions } from "./extensions";

/** The tiptap editor (its own chunk: loaded only when a form opens the WYSIWYG tab). */
const props = defineProps<{ modelValue: string; label?: string; disabled?: boolean }>();
const emit = defineEmits<{ "update:modelValue": [value: string] }>();

/** The markdown last emitted: echoes of our own updates must not reset the document (and the cursor). */
let last = props.modelValue;

const editor = useEditor({
  extensions: editorExtensions(),
  content: props.modelValue,
  contentType: "markdown",
  editable: !props.disabled,
  editorProps: {
    attributes: {
      class: "markdown prose prose-slate max-w-none dark:prose-invert min-h-48 p-3 focus:outline-none",
      role: "textbox",
      "aria-multiline": "true",
      ...(props.label ? { "aria-label": props.label } : {}),
    },
  },
  // Only user edits emit: loading markdown re-formats it, which must not mark the form as changed. Trailing
  // blank lines (tiptap ends lists and tables with them) are no content.
  onUpdate: ({ editor: e }) => {
    last = e.getMarkdown().trimEnd();
    emit("update:modelValue", last);
  },
});

watch(
  () => props.modelValue,
  (value) => {
    if (value === last || !editor.value) return;
    last = value;
    editor.value.commands.setContent(value, { contentType: "markdown", emitUpdate: false });
  },
);

watch(
  () => props.disabled,
  (disabled) => editor.value?.setEditable(!disabled, false),
);

defineExpose({ editor });
</script>

<template>
  <div data-test="wysiwyg">
    <EditorToolbar v-if="editor" :editor="editor" />
    <EditorContent :editor="editor" />
  </div>
</template>
