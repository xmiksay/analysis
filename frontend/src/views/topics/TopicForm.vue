<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute, useRouter } from "vue-router";
import { get } from "@/api/client";
import type { Topic, TopicInput } from "@/api/types";
import LoadState from "@/components/content/LoadState.vue";
import MarkdownEditor from "@/components/editor/MarkdownEditor.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import ParentSelect from "@/components/form/ParentSelect.vue";
import TagSelect from "@/components/form/TagSelect.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { topicPath } from "@/content/links";
import { buildPatch, isEmptyPatch } from "@/forms/patch";
import { assertNewSlug, found, slugify } from "@/forms/slug";
import { useNoticeStore } from "@/stores/notice";
import { useTopicsStore } from "@/stores/topics";

/** Creates a topic (no `slug`; `?parent=` preselects the parent) or edits one. */
const props = defineProps<{ slug?: string }>();
const { t } = useI18n();
const route = useRoute();
const router = useRouter();
const store = useTopicsStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<Model>();

type Model = { slug: string; title: string; description: string; parent: string; tags: string[] };

const creating = computed(() => !props.slug);
const toModel = (topic: Topic): Model => ({
  slug: topic.slug,
  title: topic.title,
  description: topic.description,
  parent: topic.parent ?? "",
  tags: topic.tags.map((tag) => tag.slug),
});
const toInput = (m: Model): TopicInput => ({ title: m.title, description: m.description, parent: m.parent, tags: m.tags });

/** Until the user types a slug of their own, it follows the title. */
let slugTouched = false;
const touchSlug = () => (slugTouched = true);
watch(
  () => f.model.value?.title,
  (title) => {
    if (creating.value && !slugTouched && f.model.value && title !== undefined) f.model.value.slug = slugify(title);
  },
);

async function init(): Promise<void> {
  const slug = props.slug;
  if (slug) {
    // Filled from a fresh read, not the cached tree: another writer (the agent, a member) may have changed the
    // topic since, and a save would write the stale fields back.
    // Its own read, not the store's `loadDetail`: another view's detail load would drop this answer.
    const [, detail] = await Promise.all([store.load(), get("/api/topics/{slug}", { params: { slug } })]);
    // Another record was opened meanwhile: its own init fills the form.
    if (slug !== props.slug) return;
    f.start(toModel(detail.topic));
  } else {
    await store.load();
    if (props.slug) return;
    const parent = typeof route.query.parent === "string" && store.bySlug.has(route.query.parent) ? route.query.parent : "";
    f.start({ slug: "", title: "", description: "", parent, tags: [] });
  }
}
watch(() => props.slug, () => void load.run(init), { immediate: true });

const cancelTo = computed(() => (props.slug ? topicPath(props.slug) : "/"));

function submit() {
  let slug = "";
  void f.submit(
    async (m, o) => {
      slug = props.slug ?? m.slug.trim();
      const isNew = creating.value;
      const body = buildPatch(isNew ? null : toInput(o), toInput(m));
      if (!isNew && isEmptyPatch(body)) return;
      // The cached tree may be stale (a topic created in another tab): ask the server.
      if (isNew) await assertNewSlug(slug, (s) => found(() => get("/api/topics/{slug}", { params: { slug: s } })));
      const { saved, created } = await store.save(slug, body);
      notice.show(topicPath(slug), saved.warnings, isNew && !created);
    },
    () => router.push(topicPath(slug)),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" data-test="topic-form" novalidate @submit.prevent="submit">
      <fieldset class="space-y-4" :disabled="f.busy.value">
        <h1 class="text-2xl font-bold">{{ creating ? t("topics.new") : t("topics.edit", { title: f.original.value?.title }) }}</h1>
        <Field v-if="creating" v-slot="{ control }" :label="t('forms.slug')" :hint="t('forms.slugHint')" :error="f.fieldError('slug')" name="slug">
          <input v-bind="control" v-model.trim="f.model.value.slug" class="input max-w-sm font-mono" data-test="slug" @input="touchSlug" />
        </Field>
        <Field v-slot="{ control }" :label="t('forms.title')" :error="f.fieldError('title')" name="title">
          <input v-bind="control" v-model="f.model.value.title" class="input" maxlength="200" data-test="title" />
        </Field>
        <Field v-slot="{ control }" :label="t('topics.parentField')" :error="f.fieldError('parent')" name="parent">
          <ParentSelect v-bind="control" v-model="f.model.value.parent" :self="slug" class="max-w-md" />
        </Field>
        <Field :label="t('forms.tags')" :error="f.fieldError('tags')" name="tags">
          <TagSelect v-model="f.model.value.tags" />
        </Field>
        <Field :label="t('topics.description')" :error="f.fieldError('description')" name="description">
          <MarkdownEditor
            v-model="f.model.value.description"
            :label="t('topics.description')"
            :invalid="!!f.fieldError('description')"
            :disabled="f.busy.value"
          />
        </Field>
        <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="cancelTo" :dirty="f.dirty.value" />
      </fieldset>
    </form>
  </LoadState>
</template>
