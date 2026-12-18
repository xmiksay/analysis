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
import { useNewsStore } from "@/stores/news";
import { useNoticeStore } from "@/stores/notice";
import { newNews, newsBody, toModel, type NewsModel } from "./model";

/** Creates a manual news item (no `id`; the URL is the upsert key) or edits one (its URL fixed). */
const props = defineProps<{ id?: string }>();
const { t } = useI18n();
const router = useRouter();
const store = useNewsStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<NewsModel>();

const creating = computed(() => !props.id);

async function init(): Promise<void> {
  const id = props.id;
  if (!id) return f.start(newNews());
  await store.loadDetail(id);
  const detail = store.detail;
  // Another record was opened meanwhile: its own init fills the form.
  if (id !== props.id || detail?.id !== id) return;
  f.start(toModel(detail));
}
watch(() => props.id, () => void load.run(init), { immediate: true });

const cancelTo = computed(() => (props.id ? `/news/${props.id}` : "/news"));

function submit() {
  let to = cancelTo.value;
  void f.submit(
    async (m, o) => {
      const isNew = creating.value;
      const body = newsBody(isNew ? null : o, m);
      if (!body) return;
      const { saved, created } = await store.save(body);
      to = `/news/${saved.id}`;
      notice.show(to, saved.warnings, isNew && !created);
    },
    () => router.push(to),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" data-test="news-form" novalidate @submit.prevent="submit">
      <fieldset class="space-y-4" :disabled="f.busy.value">
        <h1 class="text-2xl font-bold">{{ creating ? t("news.new") : t("news.edit", { title: f.original.value?.title }) }}</h1>
        <Field v-if="creating" v-slot="{ control }" :label="t('news.url')" :hint="t('news.urlHint')" :error="f.fieldError('url')" name="url">
          <input v-bind="control" v-model.trim="f.model.value.url" type="url" class="input" data-test="url" />
        </Field>
        <p v-else class="text-sm text-slate-500" data-test="url">{{ f.model.value.url }}</p>
        <Field v-slot="{ control }" :label="t('forms.title')" :error="f.fieldError('title')" name="title">
          <input v-bind="control" v-model="f.model.value.title" class="input" maxlength="500" data-test="title" />
        </Field>
        <Field v-slot="{ control }" :label="t('news.publishedAt')" :error="f.fieldError('published_at')" name="published_at">
          <input v-bind="control" v-model="f.model.value.published" type="datetime-local" class="input max-w-xs" data-test="published" />
        </Field>
        <Field :label="t('forms.tags')" :error="f.fieldError('tags')" name="tags">
          <TagSelect v-model="f.model.value.tags" />
        </Field>
        <Field :label="t('content.summary')" :error="f.fieldError('summary')" name="summary">
          <MarkdownEditor v-model="f.model.value.summary" :label="t('content.summary')" :rows="4" :disabled="f.busy.value" />
        </Field>
        <Field :label="t('news.article')" :hint="t('news.articleHint')" :error="f.fieldError('article_markdown')" name="article_markdown">
          <MarkdownEditor
            v-model="f.model.value.article"
            :label="t('news.article')"
            :invalid="!!f.fieldError('article_markdown')"
            :disabled="f.busy.value"
          />
        </Field>
        <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="cancelTo" :dirty="f.dirty.value" />
      </fieldset>
    </form>
  </LoadState>
</template>
