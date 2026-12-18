<script setup lang="ts">
import { computed, reactive, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ApiError } from "@/api/client";
import Field from "@/components/form/Field.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import { useForm } from "@/composables/useForm";
import { useAttachmentsStore, type AttachmentResult } from "@/stores/attachments";
import { formatSize, MAX_FILE_BYTES } from "@/content/attachments";

/**
 * Adds an attachment: an uploaded file (picked or dropped) or a URL the server downloads, with an optional title
 * (and, unless `compact`, description and tags). Emits the result: `created` false = the space already had these
 * bytes and this is that attachment, unchanged.
 */
const props = defineProps<{ compact?: boolean }>();
const emit = defineEmits<{ done: [result: AttachmentResult] }>();
const { t, locale } = useI18n();
const store = useAttachmentsStore();
const f = useForm();

const mode = ref<"file" | "url">("file");
const file = ref<File | null>(null);
const dragging = ref(false);
const input = ref<HTMLInputElement | null>(null);
const m = reactive({ url: "", title: "", description: "", tags: [] as string[] });

const maxSize = computed(() => formatSize(MAX_FILE_BYTES, locale.value));
/** The size check before sending: the server would refuse the bytes only after they all arrived. */
const tooLarge = computed(() => !!file.value && file.value.size > MAX_FILE_BYTES);
const fileError = computed(() => (tooLarge.value ? t("errors.fields.file.too_large") : f.fieldError("file")));

function pick(files: FileList | null | undefined) {
  file.value = files?.[0] ?? null;
}
function onDrop(event: DragEvent) {
  dragging.value = false;
  pick(event.dataTransfer?.files);
}

function reset() {
  file.value = null;
  if (input.value) input.value.value = "";
  Object.assign(m, { url: "", title: "", description: "", tags: [] });
}

/** Enter in a one-line input adds (as a form would), never submitting an enclosing form. */
function onEnter(event: KeyboardEvent) {
  const el = event.target as HTMLElement;
  if (el.tagName !== "INPUT" || (el as HTMLInputElement).type === "file" || (el as HTMLInputElement).type === "radio") return;
  event.preventDefault();
  void submit();
}

async function submit() {
  let result: AttachmentResult | null = null;
  const fields = { title: m.title, description: props.compact ? "" : m.description, tags: m.tags };
  await f.run(async () => {
    if (mode.value === "file") {
      if (!file.value) throw new ApiError(422, "validation", { file: "required" });
      if (tooLarge.value) return;
      result = await store.upload(file.value, fields);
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
        <input v-model="mode" type="radio" :value="k" :data-test="`mode-${k}`" />
        {{ t(`attachments.mode.${k}`) }}
      </label>
    </div>
    <fieldset class="space-y-3" :disabled="f.busy.value">
      <Field v-if="mode === 'file'" :label="t('attachments.file')" :hint="t('attachments.fileHint', { max: maxSize })" :error="fileError" name="file">
        <div
          class="rounded border-2 border-dashed p-4 text-center text-sm"
          :class="dragging ? 'border-blue-500 bg-blue-50 dark:bg-blue-950' : 'border-slate-300 dark:border-slate-700'"
          data-test="dropzone"
          @dragover.prevent="dragging = true"
          @dragleave="dragging = false"
          @drop.prevent="onDrop"
        >
          <p v-if="file" data-test="picked">{{ file.name }} · {{ formatSize(file.size, locale) }}</p>
          <p v-else class="text-slate-500">{{ t("attachments.drop") }}</p>
          <input
            ref="input"
            type="file"
            class="mt-2 text-xs"
            :aria-label="t('attachments.file')"
            data-test="file"
            @change="pick(($event.target as HTMLInputElement).files)"
          />
        </div>
      </Field>
      <Field v-else v-slot="{ control }" :label="t('attachments.url')" :hint="t('attachments.urlHint')" :error="f.fieldError('url')" name="url">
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
        <button type="button" class="btn-primary" :disabled="f.busy.value || tooLarge" data-test="add-submit" @click="submit">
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
