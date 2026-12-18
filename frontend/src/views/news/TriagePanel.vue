<script setup lang="ts">
import { ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import Field from "@/components/form/Field.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import TopicCheckboxes from "@/components/form/TopicCheckboxes.vue";
import { useForm } from "@/composables/useForm";
import { isEmptyPatch } from "@/forms/patch";
import { useNewsStore } from "@/stores/news";
import { useNoticeStore } from "@/stores/notice";
import { triageBody, triageModel, type TriageModel, type TriageState } from "./triage";

/** One item's triage: topics, tags and ignore / restore, saved in one write of only what changed. */
const props = defineProps<{ item: TriageState }>();
const emit = defineEmits<{ done: []; cancel: [] }>();
const { t } = useI18n();
const route = useRoute();
const store = useNewsStore();
const notice = useNoticeStore();
const form = useForm();

const snapshot = (item: TriageState): TriageState => ({ ...item, topics: [...item.topics], tags: [...item.tags] });
/**
 * The item as it was when the form opened: the write is diffed against it, not against the live row, so a change
 * made meanwhile by someone else (a bulk run, an MCP triage, the polled detail) is never sent back over.
 */
const original = ref<TriageState>(snapshot(props.item));
const model = ref<TriageModel>(triageModel(props.item));
// Only another item resets the form: the open detail is re-read while its article is polled.
watch(
  () => props.item.id,
  () => {
    original.value = snapshot(props.item);
    model.value = triageModel(props.item);
  },
);

async function submit() {
  const body = triageBody(original.value, model.value);
  if (isEmptyPatch(body)) return emit("done");
  const saved = await form.run(async () => {
    const result = await store.triage(props.item.id, body);
    notice.show(route.path, result.warnings);
  });
  if (saved) emit("done");
}
</script>

<template>
  <form class="space-y-3 rounded border border-slate-200 p-3 dark:border-slate-800" data-test="triage-form" novalidate @submit.prevent="submit">
    <fieldset class="space-y-3" :disabled="form.busy.value">
      <Field :label="t('triage.topics')" :error="form.fieldError('topics')" name="topics">
        <TopicCheckboxes v-model="model.topics" />
      </Field>
      <Field :label="t('forms.tags')" :error="form.fieldError('tags')" name="tags">
        <TagSelect v-model="model.tags" />
      </Field>
      <label class="flex items-start gap-2 text-sm">
        <input v-model="model.ignored" type="checkbox" class="mt-1" :disabled="item.status === 'analyzed'" data-test="triage-ignored" />
        <span>
          <span class="font-medium">{{ t("triage.ignored") }}</span>
          <span class="block text-xs text-slate-500">
            {{ item.status === "analyzed" ? t("triage.analyzedHint") : t("triage.ignoredHint") }}
          </span>
        </span>
      </label>
      <div class="flex flex-wrap items-center gap-3">
        <button type="submit" class="btn-primary" data-test="triage-save">{{ t("common.save") }}</button>
        <button type="button" class="btn" data-test="triage-cancel" @click="emit('cancel')">{{ t("common.cancel") }}</button>
        <p v-if="form.formMessage.value" class="error" role="alert" data-test="triage-error">{{ form.formMessage.value }}</p>
      </div>
    </fieldset>
  </form>
</template>
