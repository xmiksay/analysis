<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ApiError } from "@/api/client";
import Field from "@/components/form/Field.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import { useForm } from "@/composables/useForm";
import { useAttachmentsStore, type AttachmentResult } from "@/stores/attachments";
import { ACCEPT, EXTRACTION_FAILURES, formatSize, MAX_FILE_BYTES } from "@/content/attachments";

/**
 * Adds an attachment: an uploaded file (picked or dropped) or a URL the server downloads, with an optional title
 * (and, unless `compact`, description and tags). Emits the result: `created` false = the space already had these
 * bytes and this is that attachment, unchanged. A document is converted to markdown while the request waits.
 */
const props = defineProps<{ compact?: boolean }>();
const emit = defineEmits<{ done: [result: AttachmentResult] }>();
const { t, locale } = useI18n();
const store = useAttachmentsStore();
const f = useForm();

const mode = ref<"file" | "url">("file");
const file = ref<File | null>(null);
/** A drop refused before sending: several files, or a folder. */
const dropError = ref<"" | "too_many" | "folder">("");
/** Nested dragenter / dragleave pairs over the zone (its children fire them too): > 0 while a drag is over it. */
const depth = ref(0);
const input = ref<HTMLInputElement | null>(null);
const m = reactive({ url: "", title: "", description: "", tags: [] as string[] });
/** Aborts an upload in flight when the form goes away (the picker closed, another page opened). */
const controller = new AbortController();

const maxSize = computed(() => formatSize(MAX_FILE_BYTES, locale.value));
/** The size check before sending: the server would refuse the bytes only after they all arrived. */
const tooLarge = computed(() => !!file.value && file.value.size > MAX_FILE_BYTES);
const fileError = computed(() => {
  if (dropError.value) return t(`errors.fields.file.${dropError.value}`);
  if (tooLarge.value) return t("errors.fields.file.too_large");
  return reasonMessage(f.error.value?.fields.file);
});

/** A failed extraction answers one of a few fixed texts: localized when known, else shown as sent. */
function reasonMessage(reason: string | undefined): string {
  if (!reason) return "";
  const key = EXTRACTION_FAILURES[reason];
  if (key) return t(`errors.fields.file.${key}`);
  return /^[a-z_]+$/.test(reason) ? f.fieldError("file") : reason;
}
/** A downloaded file is refused as `fields.file` too: shown at the URL, the only field of that mode. */
const urlError = computed(() => f.fieldError("url") || reasonMessage(f.error.value?.fields.file));

function pick(files: FileList | null | undefined) {
  dropError.value = "";
  file.value = files?.[0] ?? null;
}
function onDrop(event: DragEvent) {
  depth.value = 0;
  const data = event.dataTransfer;
  const files = data?.files;
  const folder = [...(data?.items ?? [])].some((item) => item.webkitGetAsEntry?.()?.isDirectory);
  if (folder || (files?.length ?? 0) > 1) {
    file.value = null;
    if (input.value) input.value.value = "";
    dropError.value = folder ? "folder" : "too_many";
    return;
  }
  pick(files);
}

const hasFiles = (event: DragEvent) => !!event.dataTransfer?.types.includes("Files");
/**
 * A file dropped just outside the zone would make the browser open it, leaving the page and the form: while the
 * form is open such a drop does nothing. A drop target of its own (the zone, the editor) has already handled it.
 */
function guardDrag(event: DragEvent) {
  if (event.defaultPrevented || !hasFiles(event)) return;
  event.preventDefault();
  if (event.type === "dragover") event.dataTransfer!.dropEffect = "none";
}
onMounted(() => {
  window.addEventListener("dragover", guardDrag);
  window.addEventListener("drop", guardDrag);
});
onBeforeUnmount(() => {
  window.removeEventListener("dragover", guardDrag);
  window.removeEventListener("drop", guardDrag);
  controller.abort();
});

function reset() {
  file.value = null;
  if (input.value) input.value.value = "";
  Object.assign(m, { url: "", title: "", description: "", tags: [] });
}

/** Text-like inputs, where Enter adds (as in a form). */
const TEXT_TYPES = new Set(["text", "url", "search", "email", "tel", "number", "password"]);

/**
 * Enter never submits an enclosing form (implicit submission, also from a radio button): only the controls that
 * give Enter a meaning of their own keep it (a textarea's newline, a button's or link's click, opening the file
 * picker). In a text-like input it adds, unless it confirms an IME composition.
 */
function onEnter(event: KeyboardEvent) {
  const el = event.target as HTMLElement;
  if (event.isComposing || ["TEXTAREA", "BUTTON", "A"].includes(el.tagName)) return;
  if (el instanceof HTMLInputElement && el.type === "file") return;
  event.preventDefault();
  if (el instanceof HTMLInputElement && TEXT_TYPES.has(el.type)) void submit();
}

async function submit() {
  if (f.busy.value) return;
  let result: AttachmentResult | null = null;
  const fields = { title: m.title, description: props.compact ? "" : m.description, tags: m.tags };
  await f.run(async () => {
    if (mode.value === "file") {
      if (dropError.value) return;
      if (!file.value) throw new ApiError(422, "validation", { file: "required" });
      if (tooLarge.value) return;
      try {
        result = await store.upload(file.value, fields, controller.signal);
      } catch (e) {
        // The form went away: nobody waits for the result.
        if (!(e instanceof ApiError && e.code === "aborted")) throw e;
      }
    } else {
      const url = m.url.trim();
      if (!url) throw new ApiError(422, "validation", { url: "required" });
      result = await store.fromUrl({
        url,
        title: fields.title.trim() || undefined,
        description: fields.description.trim() || undefined,
        tags: fields.tags.length ? fields.tags : undefined,
      });
    }
  });
  if (result) {
    reset();
    emit("done", result);
  }
}
</script>

<template>
  <!-- Not a <form>: it also sits inside a record's form (the editor's picker), and forms cannot nest. -->
  <div class="space-y-3" data-test="add-attachment" @keydown.enter="onEnter">
    <div role="radiogroup" :aria-label="t('attachments.add')" class="flex gap-4 text-sm">
      <label v-for="k in ['file', 'url'] as const" :key="k" class="flex items-center gap-1">
        <input v-model="mode" type="radio" :value="k" :disabled="f.busy.value" :data-test="`mode-${k}`" />
        {{ t(`attachments.mode.${k}`) }}
      </label>
    </div>
    <fieldset class="space-y-3" :disabled="f.busy.value">
      <Field v-if="mode === 'file'" :label="t('attachments.file')" :hint="t('attachments.fileHint', { max: maxSize })" :error="fileError" name="file">
        <div
          class="rounded border-2 border-dashed p-4 text-center text-sm"
          :class="depth > 0 ? 'border-blue-500 bg-blue-50 dark:bg-blue-950' : 'border-slate-300 dark:border-slate-700'"
          data-test="dropzone"
          @dragenter.prevent="depth++"
          @dragover.prevent
          @dragleave="depth = Math.max(0, depth - 1)"
          @drop.prevent="onDrop"
        >
          <p v-if="file" data-test="picked">{{ file.name }} · {{ formatSize(file.size, locale) }}</p>
          <p v-else class="text-slate-500">{{ t("attachments.drop") }}</p>
          <input
            ref="input"
            type="file"
            class="mt-2 text-xs"
            :accept="ACCEPT"
            :aria-label="t('attachments.file')"
            data-test="file"
            @change="pick(($event.target as HTMLInputElement).files)"
          />
        </div>
      </Field>
      <Field v-else v-slot="{ control }" :label="t('attachments.url')" :hint="t('attachments.urlHint')" :error="urlError" name="url">
        <input v-bind="control" v-model="m.url" type="url" class="input font-mono" maxlength="2048" data-test="url" />
      </Field>
      <Field v-slot="{ control }" :label="t('attachments.title')" :hint="t('attachments.titleHint')" :error="f.fieldError('title')" name="title">
        <input v-bind="control" v-model="m.title" class="input" maxlength="200" data-test="add-title" />
      </Field>
      <template v-if="!compact">
        <Field v-slot="{ control }" :label="t('attachments.description')" :hint="t('attachments.descriptionHint')" :error="f.fieldError('description')" name="description">
          <textarea v-bind="control" v-model="m.description" rows="3" class="input font-mono" maxlength="20000" data-test="description"></textarea>
        </Field>
        <Field :label="t('forms.tags')" :error="f.fieldError('tags')" name="tags">
          <TagSelect v-model="m.tags" />
        </Field>
      </template>
      <div class="flex flex-wrap items-center gap-3">
        <button type="button" class="btn-primary" :disabled="f.busy.value || tooLarge || (mode === 'file' && !!dropError)" data-test="add-submit" @click="submit">
          {{ mode === "file" ? t("attachments.upload") : t("attachments.download") }}
        </button>
        <span v-if="f.busy.value" class="text-xs text-slate-500" role="status" data-test="uploading">
          {{ mode === "file" ? t("attachments.uploading") : t("attachments.downloading") }}
        </span>
        <p v-if="f.formMessage.value" class="error" role="alert" data-test="add-error">{{ f.formMessage.value }}</p>
      </div>
    </fieldset>
  </div>
</template>
