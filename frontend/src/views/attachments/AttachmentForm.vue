<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import LoadState from "@/components/content/LoadState.vue";
import MarkdownEditor from "@/components/editor/MarkdownEditor.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { buildPatch, isEmptyPatch } from "@/forms/patch";
import { useAttachmentsStore } from "@/stores/attachments";
import { useNoticeStore } from "@/stores/notice";
import { attachmentPath } from "@/content/attachments";
import { toEditModel, type EditModel } from "./model";

/** Edits an attachment's metadata (a merge `PUT`; the file never changes). */
const props = defineProps<{ id: string }>();
const { t } = useI18n();
const router = useRouter();
const store = useAttachmentsStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<EditModel>();

async function init(): Promise<void> {
  const id = props.id;
  await store.loadDetail(id);
  const detail = store.detail;
  // Another record was opened meanwhile: its own init fills the form.
  if (id !== props.id || detail?.id !== id) return;
  f.start(toEditModel(detail));
}
watch(() => props.id, () => void load.run(init), { immediate: true });

const path = computed(() => attachmentPath(props.id));

function submit() {
  void f.submit(
    async (m, o) => {
      const body = buildPatch(o, m);
      if (isEmptyPatch(body)) return;
      const saved = await store.update(props.id, body);
      notice.show(path.value, saved.warnings);
    },
    () => router.push(path.value),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" data-test="attachment-form" novalidate @submit.prevent="submit">
      <fieldset class="space-y-4" :disabled="f.busy.value">
        <h1 class="text-2xl font-bold">{{ t("attachments.edit", { title: f.original.value?.title }) }}</h1>
        <Field v-slot="{ control }" :label="t('attachments.title')" :error="f.fieldError('title')" name="title">
          <input v-bind="control" v-model="f.model.value.title" class="input" maxlength="200" data-test="edit-title" />
        </Field>
        <Field :label="t('attachments.description')" :error="f.fieldError('description')" name="description">
          <MarkdownEditor
            v-model="f.model.value.description"
            :label="t('attachments.description')"
            :invalid="!!f.fieldError('description')"
            :disabled="f.busy.value"
            :rows="8"
          />
        </Field>
        <Field :label="t('forms.tags')" :error="f.fieldError('tags')" name="tags">
          <TagSelect v-model="f.model.value.tags" />
        </Field>
        <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="path" :dirty="f.dirty.value" />
      </fieldset>
    </form>
  </LoadState>
</template>
