<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import { ApiError, get } from "@/api/client";
import type { PageView } from "@/api/types";
import LoadState from "@/components/content/LoadState.vue";
import MarkdownEditor from "@/components/editor/MarkdownEditor.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { pagePath, topicPath } from "@/content/links";
import { buildPatch, isEmptyPatch } from "@/forms/patch";
import { assertNewSlug, found, slugify } from "@/forms/slug";
import { useNoticeStore } from "@/stores/notice";
import { usePagesStore } from "@/stores/pages";
import { useTopicsStore } from "@/stores/topics";

/**
 * An overview page of the topic `slug`: new (neither `page` nor `review`) or `page` edited; or, with `review`,
 * the topic's review (written the first time when it does not exist yet).
 */
const props = defineProps<{ slug: string; page?: string; review?: boolean }>();
const { t } = useI18n();
const router = useRouter();
const store = usePagesStore();
const topics = useTopicsStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<Model>();

type Model = { slug: string; title: string; summary: string; body: string; tags: string[] };
const EMPTY: Model = { slug: "", title: "", summary: "", body: "", tags: [] };

/** No stored record yet: a new page, or a review not written so far. */
const creating = ref(false);
const isReview = computed(() => !!props.review);

const toModel = (p: PageView): Model => ({
  slug: p.slug ?? "",
  title: p.title ?? "",
  summary: p.summary,
  body: p.body,
  tags: p.tags.map((tag) => tag.slug),
});
/** The review has no title (and neither has a slug in the body: it is the path). */
const toInput = (m: Model) =>
  isReview.value ? { summary: m.summary, body: m.body, tags: m.tags } : { title: m.title, summary: m.summary, body: m.body, tags: m.tags };

let slugTouched = false;
const touchSlug = () => (slugTouched = true);
watch(
  () => f.model.value?.title,
  (title) => {
    if (creating.value && !isReview.value && !slugTouched && f.model.value && title !== undefined) {
      f.model.value.slug = slugify(title);
    }
  },
);

const key = () => `${props.slug}/${props.review ? "" : (props.page ?? "+")}`;

async function init(): Promise<void> {
  const opened = key();
  // Another record was opened meanwhile: its own init fills the form.
  const fresh = () => key() === opened;
  topics.load().catch(() => undefined);
  const r = props.review ? { topic: props.slug, page: null } : props.page ? { topic: props.slug, page: props.page } : null;
  if (!r) {
    // A new page: the topic must exist.
    await topics.loadDetail(props.slug);
    if (fresh()) startNew();
    return;
  }
  try {
    await store.load(r);
  } catch (e) {
    if (!(r.page === null && e instanceof ApiError && e.status === 404)) throw e;
    // No review yet: the topic must exist for the first one.
    await topics.loadDetail(props.slug);
    if (fresh()) startNew();
    return;
  }
  const current = store.current;
  if (!fresh() || !current || current.topic !== r.topic || (current.slug ?? null) !== r.page) return;
  creating.value = false;
  f.start(toModel(current));
}

function startNew(): void {
  creating.value = true;
  slugTouched = false;
  f.start({ ...EMPTY });
}
watch(() => [props.slug, props.page, props.review], () => void load.run(init), { immediate: true });

const target = computed(() => pagePath(props.slug, props.review ? null : (props.page ?? f.model.value?.slug)));
const cancelTo = computed(() => (props.page || (props.review && !creating.value) ? target.value : topicPath(props.slug)));
const heading = computed(() => {
  if (isReview.value) return t("topics.reviewOf", { topic: topics.title(props.slug) });
  return creating.value ? t("pages.new", { topic: topics.title(props.slug) }) : t("pages.edit", { title: f.original.value?.title });
});

function submit() {
  let path = "";
  void f.submit(
    async (m, o) => {
      const page = props.review ? null : (props.page ?? m.slug.trim());
      const isNew = creating.value;
      path = pagePath(props.slug, page);
      const body = buildPatch(isNew ? null : toInput(o), toInput(m));
      if (!isNew && isEmptyPatch(body)) return;
      if (isNew && page !== null) {
        await assertNewSlug(page, (p) =>
          found(() => get("/api/topics/{slug}/overview/{page}", { params: { slug: props.slug, page: p } })),
        );
      }
      const { saved, created } = await store.save({ topic: props.slug, page }, body);
      notice.show(path, saved.warnings, isNew && !created);
    },
    () => router.push(path),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" data-test="page-form" novalidate @submit.prevent="submit">
      <fieldset class="space-y-4" :disabled="f.busy.value">
        <h1 class="text-2xl font-bold">{{ heading }}</h1>
        <Field
          v-if="creating && !isReview"
          v-slot="{ control }"
          :label="t('forms.slug')"
          :hint="t('forms.slugHint')"
          :error="f.fieldError('slug')"
          name="slug"
        >
          <input v-bind="control" v-model.trim="f.model.value.slug" class="input max-w-sm font-mono" data-test="slug" @input="touchSlug" />
        </Field>
        <Field v-if="!isReview" v-slot="{ control }" :label="t('forms.title')" :error="f.fieldError('title')" name="title">
          <input v-bind="control" v-model="f.model.value.title" class="input" maxlength="200" data-test="title" />
        </Field>
        <Field :label="t('forms.tags')" :error="f.fieldError('tags')" name="tags">
          <TagSelect v-model="f.model.value.tags" />
        </Field>
        <Field :label="t('content.summary')" :error="f.fieldError('summary')" name="summary">
          <MarkdownEditor v-model="f.model.value.summary" :label="t('content.summary')" :rows="4" :disabled="f.busy.value" />
        </Field>
        <Field :label="t('forms.body')" :error="f.fieldError('body')" name="body">
          <MarkdownEditor v-model="f.model.value.body" :label="t('forms.body')" :invalid="!!f.fieldError('body')" :disabled="f.busy.value" />
        </Field>
        <p v-if="!creating" class="text-xs text-slate-500">{{ t("pages.versionHint") }}</p>
        <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="cancelTo" :dirty="f.dirty.value" />
      </fieldset>
    </form>
  </LoadState>
</template>
