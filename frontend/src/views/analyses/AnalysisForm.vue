<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute, useRouter } from "vue-router";
import { get } from "@/api/client";
import LoadState from "@/components/content/LoadState.vue";
import MarkdownEditor from "@/components/editor/MarkdownEditor.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import TopicCheckboxes from "@/components/form/TopicCheckboxes.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { IMPACTS, RELEVANCES } from "@/content/enums";
import { buildPatch } from "@/forms/patch";
import { assertNewSlug, found, slugify } from "@/forms/slug";
import { useAnalysesStore } from "@/stores/analyses";
import { useNoticeStore } from "@/stores/notice";
import { CONFIDENCES, newAnalysis, toInput, toModel, WRITE_STATUSES, type AnalysisModel } from "./model";
import NewsLinksEditor from "./NewsLinksEditor.vue";
import SourcesEditor from "./SourcesEditor.vue";

/** Creates an analysis (no `slug`; `?topic=` preselects a topic) or edits one. */
const props = defineProps<{ slug?: string }>();
const { t } = useI18n();
const route = useRoute();
const router = useRouter();
const store = useAnalysesStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<AnalysisModel>();

const creating = computed(() => !props.slug);
const path = (slug: string) => `/analyses/${slug}`;

let slugTouched = false;
const touchSlug = () => (slugTouched = true);
watch(
  () => f.model.value?.title,
  (title) => {
    if (creating.value && !slugTouched && f.model.value && title !== undefined) f.model.value.slug = slugify(title);
  },
);

async function init(): Promise<void> {
  if (props.slug) {
    await store.loadDetail(props.slug);
    f.start(toModel(store.detail!));
  } else {
    const topic = route.query.topic;
    f.start(newAnalysis(typeof topic === "string" && topic ? [topic] : []));
  }
}
watch(() => props.slug, () => void load.run(init), { immediate: true });

const cancelTo = computed(() => (props.slug ? path(props.slug) : "/analyses"));

function submit() {
  let slug = "";
  void f.submit(
    async (m, o) => {
      slug = props.slug ?? m.slug.trim();
      if (creating.value) {
        await assertNewSlug(slug, (s) => found(() => get("/api/analyses/{slug}", { params: { slug: s } })));
      }
      const saved = await store.save(slug, buildPatch(creating.value ? null : toInput(o), toInput(m)));
      notice.show(path(slug), saved.warnings);
    },
    () => router.push(path(slug)),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" class="space-y-4" data-test="analysis-form" novalidate @submit.prevent="submit">
      <h1 class="text-2xl font-bold">
        {{ creating ? t("analyses.new") : t("analyses.edit", { title: f.original.value?.title }) }}
      </h1>
      <Field v-if="creating" :label="t('forms.slug')" :hint="t('forms.slugHint')" :error="f.fieldError('slug')" name="slug">
        <input v-model.trim="f.model.value.slug" class="input max-w-sm font-mono" data-test="slug" @input="touchSlug" />
      </Field>
      <Field :label="t('forms.title')" :error="f.fieldError('title')" name="title">
        <input v-model="f.model.value.title" class="input" maxlength="200" data-test="title" />
      </Field>

      <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <Field :label="t('analyses.relevance')" :error="f.fieldError('relevance')" name="relevance">
          <select v-model="f.model.value.relevance" class="input" data-test="relevance">
            <option v-for="r in RELEVANCES" :key="r" :value="r">{{ t(`relevance.${r}`) }}</option>
          </select>
        </Field>
        <Field :label="t('analyses.impact')" :error="f.fieldError('impact')" name="impact">
          <select v-model="f.model.value.impact" class="input" data-test="impact">
            <option v-for="i in IMPACTS" :key="i" :value="i">{{ t(`impact.${i}`) }}</option>
          </select>
        </Field>
        <Field :label="t('analyses.confidence')" :error="f.fieldError('confidence')" name="confidence">
          <select v-model="f.model.value.confidence" class="input" data-test="confidence">
            <option v-for="c in CONFIDENCES" :key="c" :value="c">{{ t(`confidence.${c}`) }}</option>
          </select>
        </Field>
        <Field :label="t('filters.status')" :error="f.fieldError('status')" :hint="t('analyses.statusHint')" name="status">
          <select v-model="f.model.value.status" class="input" data-test="status">
            <option v-for="s in WRITE_STATUSES" :key="s" :value="s">{{ t(`analysisStatus.${s}`) }}</option>
          </select>
        </Field>
      </div>

      <Field :label="t('analyses.topics')" :error="f.fieldError('topics')" name="topics">
        <TopicCheckboxes v-model="f.model.value.topics" />
      </Field>
      <Field :label="t('forms.tags')" :error="f.fieldError('tags')" name="tags">
        <TagSelect v-model="f.model.value.tags" />
      </Field>
      <Field :label="t('analyses.keywords')" :hint="t('analyses.keywordsHint')" :error="f.fieldError('keywords')" name="keywords">
        <input v-model="f.model.value.keywords" class="input" data-test="keywords" />
      </Field>
      <Field :label="t('content.summary')" :error="f.fieldError('summary')" name="summary">
        <MarkdownEditor v-model="f.model.value.summary" :label="t('content.summary')" :rows="4" />
      </Field>
      <Field :label="t('forms.body')" :error="f.fieldError('body')" name="body">
        <MarkdownEditor v-model="f.model.value.body" :label="t('forms.body')" :invalid="!!f.fieldError('body')" />
      </Field>
      <Field :label="t('analyses.sources')" name="sources">
        <SourcesEditor v-model="f.model.value.sources" :errors="f.fieldErrors('sources')" />
      </Field>
      <Field :label="t('analyses.news')" :error="f.fieldError('news')" name="news">
        <NewsLinksEditor v-model="f.model.value.news" />
      </Field>
      <Field :label="t('analyses.supersedes')" :hint="t('analyses.supersedesHint')" :error="f.fieldError('supersedes')" name="supersedes">
        <input v-model.trim="f.model.value.supersedes" class="input max-w-sm font-mono" data-test="supersedes" />
      </Field>
      <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="cancelTo" :dirty="f.dirty.value" />
    </form>
  </LoadState>
</template>
