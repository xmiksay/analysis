<script setup lang="ts">
import type { Editor } from "@tiptap/core";
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { BLOCK_TEMPLATES, isEditorLink } from "./extensions";

const props = defineProps<{ editor: Editor }>();
const { t } = useI18n();
const linkError = ref(false);

type Level = 1 | 2 | 3;
const LEVELS: Level[] = [1, 2, 3];

const chain = () => props.editor.chain().focus();

const MARKS = [
  { name: "bold", label: "B", run: () => chain().toggleBold().run() },
  { name: "italic", label: "I", run: () => chain().toggleItalic().run() },
  { name: "code", label: "</>", run: () => chain().toggleCode().run() },
] as const;
const BLOCKS = [
  { name: "bulletList", label: "•", run: () => chain().toggleBulletList().run() },
  { name: "orderedList", label: "1.", run: () => chain().toggleOrderedList().run() },
  { name: "taskList", label: "☐", run: () => chain().toggleTaskList().run() },
  { name: "blockquote", label: "❝", run: () => chain().toggleBlockquote().run() },
  { name: "codeBlock", label: "{ }", run: () => chain().toggleCodeBlock().run() },
] as const;

// The editor re-renders the toolbar through its `transaction` updates (useEditor triggers them).
const heading = computed(() => LEVELS.find((level) => props.editor.isActive("heading", { level })) ?? 0);
const inTable = computed(() => props.editor.isActive("table"));

function onHeading(event: Event) {
  const level = Number((event.target as HTMLSelectElement).value);
  if (level) chain().setHeading({ level: level as Level }).run();
  else chain().setParagraph().run();
}

/** A chart / diagram block (a fenced code block with its info string) from a template, after a code block the cursor is in. */
function insertBlock(language: keyof typeof BLOCK_TEMPLATES) {
  const block = { type: "codeBlock", attrs: { language }, content: [{ type: "text", text: BLOCK_TEMPLATES[language] }] };
  if (props.editor.isActive("codeBlock")) chain().insertContentAt(props.editor.state.selection.$from.after(), block).run();
  else chain().insertContent(block).run();
}

/** Asks for the target; empty removes the link, anything off the renderer's allow-list is refused. */
function link() {
  const current = String(props.editor.getAttributes("link").href ?? "");
  const answer = window.prompt(t("editor.linkPrompt"), current);
  if (answer === null) return;
  const url = answer.trim();
  linkError.value = false;
  if (url === "") {
    chain().extendMarkRange("link").unsetLink().run();
  } else if (isEditorLink(url)) {
    chain().extendMarkRange("link").setLink({ href: url }).run();
  } else {
    linkError.value = true;
  }
}
</script>

<template>
  <div class="space-y-1">
    <div
      role="toolbar"
      :aria-label="t('editor.toolbar')"
      class="flex flex-wrap items-center gap-1 border-b border-slate-200 p-1 dark:border-slate-800"
      data-test="toolbar"
    >
      <select
        class="input py-0.5"
        :value="heading"
        :aria-label="t('editor.heading')"
        data-test="tb-heading"
        @change="onHeading"
      >
        <option :value="0">{{ t("editor.paragraph") }}</option>
        <option v-for="l in LEVELS" :key="l" :value="l">{{ t("editor.headingLevel", { level: l }) }}</option>
      </select>
      <button
        v-for="b in [...MARKS, ...BLOCKS]"
        :key="b.name"
        type="button"
        class="btn min-w-8 px-2"
        :class="{ 'bg-slate-200 dark:bg-slate-700': editor.isActive(b.name) }"
        :title="t(`editor.${b.name}`)"
        :aria-label="t(`editor.${b.name}`)"
        :aria-pressed="editor.isActive(b.name)"
        :data-test="`tb-${b.name}`"
        @click="b.run"
      >
        {{ b.label }}
      </button>
      <button
        type="button"
        class="btn px-2"
        :class="{ 'bg-slate-200 dark:bg-slate-700': editor.isActive('link') }"
        :title="t('editor.link')"
        :aria-pressed="editor.isActive('link')"
        data-test="tb-link"
        @click="link"
      >
        {{ t("editor.link") }}
      </button>
      <button
        type="button"
        class="btn px-2"
        :title="t('editor.table')"
        data-test="tb-table"
        @click="chain().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run()"
      >
        {{ t("editor.table") }}
      </button>
      <button type="button" class="btn px-2" :title="t('editor.insertChart')" data-test="tb-chart" @click="insertBlock('chart')">
        {{ t("editor.chart") }}
      </button>
      <button type="button" class="btn px-2" :title="t('editor.insertDiagram')" data-test="tb-mermaid" @click="insertBlock('mermaid')">
        {{ t("editor.diagram") }}
      </button>
      <template v-if="inTable">
        <button type="button" class="btn px-2" data-test="tb-row" @click="chain().addRowAfter().run()">
          {{ t("editor.addRow") }}
        </button>
        <button type="button" class="btn px-2" data-test="tb-col" @click="chain().addColumnAfter().run()">
          {{ t("editor.addColumn") }}
        </button>
        <button type="button" class="btn px-2" data-test="tb-del-table" @click="chain().deleteTable().run()">
          {{ t("editor.deleteTable") }}
        </button>
      </template>
      <span class="mx-1 h-5 w-px bg-slate-300 dark:bg-slate-700" aria-hidden="true"></span>
      <button
        type="button"
        class="btn px-2"
        :title="t('editor.undo')"
        :aria-label="t('editor.undo')"
        :disabled="!editor.can().undo()"
        data-test="tb-undo"
        @click="chain().undo().run()"
      >
        ↶
      </button>
      <button
        type="button"
        class="btn px-2"
        :title="t('editor.redo')"
        :aria-label="t('editor.redo')"
        :disabled="!editor.can().redo()"
        data-test="tb-redo"
        @click="chain().redo().run()"
      >
        ↷
      </button>
    </div>
    <p v-if="linkError" class="error px-1" data-test="link-error">{{ t("editor.linkInvalid") }}</p>
  </div>
</template>
