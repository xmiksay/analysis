<script setup lang="ts">
import { nextTick, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { AttachmentSummary } from "@/api/types";
import { useAction } from "@/composables/useAction";
import { formatSize } from "@/content/attachments";
import { useAttachmentsStore, type AttachmentResult } from "@/stores/attachments";
import AddAttachment from "./AddAttachment.vue";

/**
 * Picks an attachment to link: found by text (newest first without one), or uploaded / downloaded right here. A
 * non-modal dialog: the search box takes the focus, Escape closes it (the opener gets the focus back).
 */
const emit = defineEmits<{ pick: [attachment: { id: string; title: string }]; close: [] }>();
const { t, locale } = useI18n();
const store = useAttachmentsStore();
const search = useAction();
const q = ref("");
const found = ref<AttachmentSummary[]>([]);
const adding = ref(false);
const searchBox = ref<HTMLInputElement | null>(null);

async function find() {
  const text = q.value.trim();
  await search.run(async () => (found.value = await store.find(text)));
}

const onAdded = ({ saved }: AttachmentResult) => emit("pick", { id: saved.id, title: saved.title });

const focusSearch = () => searchBox.value?.focus();

/** Escape closes the picker, not a dialog around it (an enclosing one would close too). */
function onEscape(event: KeyboardEvent) {
  if (event.isComposing) return;
  event.stopPropagation();
  emit("close");
}

// Back from adding: the search box again.
watch(adding, (on) => void (on ? undefined : nextTick(focusSearch)));

onMounted(() => {
  focusSearch();
  void find();
});
</script>

<template>
  <div
    role="dialog"
    :aria-label="t('editor.attachment')"
    class="space-y-3 border-b border-slate-200 p-3 text-sm dark:border-slate-800"
    data-test="attachment-picker"
    @keydown.esc="onEscape"
  >
    <div class="flex flex-wrap items-center gap-2">
      <span class="font-medium">{{ t("editor.attachment") }}</span>
      <button type="button" class="btn ml-auto" :aria-expanded="adding" data-test="picker-add" @click="adding = !adding">
        {{ t("attachments.add") }}
      </button>
      <button type="button" class="btn px-2" :aria-label="t('common.close')" data-test="picker-close" @click="emit('close')">×</button>
    </div>
    <AddAttachment v-if="adding" compact @done="onAdded" />
    <template v-else>
      <!-- Not a nested <form>: the picker sits inside the record's form, Enter must not submit that one. -->
      <div class="flex gap-2">
        <input
          ref="searchBox"
          v-model="q"
          type="search"
          class="input flex-1"
          :aria-label="t('editor.attachmentSearch')"
          :placeholder="t('editor.attachmentSearch')"
          data-test="picker-q"
          @keydown.enter.prevent="find"
        />
        <button type="button" class="btn" :disabled="search.busy.value" data-test="picker-find" @click="find">{{ t("filters.apply") }}</button>
      </div>
      <p v-if="search.message.value" class="error" role="alert">{{ search.message.value }}</p>
      <ul v-else-if="found.length" class="max-h-60 divide-y divide-slate-200 overflow-y-auto dark:divide-slate-800">
        <li v-for="a in found" :key="a.id">
          <button type="button" class="w-full px-1 py-1.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800" :data-test="`pick-${a.id}`" @click="emit('pick', a)">
            <span class="font-medium">{{ a.title }}</span>
            <span class="ml-2 text-xs text-slate-500">{{ a.filename }} · {{ formatSize(a.size, locale) }}</span>
          </button>
        </li>
      </ul>
      <p v-else-if="!search.busy.value" class="text-slate-500">{{ t("attachments.none") }}</p>
    </template>
  </div>
</template>
