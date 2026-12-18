<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import { get } from "@/api/client";
import type { Skill, SkillInput } from "@/api/types";
import LoadState from "@/components/content/LoadState.vue";
import MarkdownEditor from "@/components/editor/MarkdownEditor.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { buildPatch } from "@/forms/patch";
import { assertNewSlug, found, slugify } from "@/forms/slug";
import { useSkillsStore } from "@/stores/skills";

/** Creates a skill (no `slug`) or edits one. */
const props = defineProps<{ slug?: string }>();
const { t } = useI18n();
const router = useRouter();
const store = useSkillsStore();
const load = useAction();
const f = useEditForm<Model>();

type Model = { slug: string; name: string; description: string; body: string };
/** docs/api/domain.md → Skills: one line of 1–300 characters. */
const DESCRIPTION_MAX = 300;

const creating = computed(() => !props.slug);
const toModel = (s: Skill): Model => ({ slug: s.slug, name: s.name, description: s.description, body: s.body });
const toInput = (m: Model): SkillInput => ({ name: m.name, description: m.description, body: m.body });
const path = (slug: string) => `/skills/${slug}`;

let slugTouched = false;
const touchSlug = () => (slugTouched = true);
watch(
  () => f.model.value?.name,
  (name) => {
    if (creating.value && !slugTouched && f.model.value && name !== undefined) f.model.value.slug = slugify(name);
  },
);

async function init(): Promise<void> {
  if (props.slug) {
    await store.loadDetail(props.slug);
    f.start(toModel(store.detail!));
  } else {
    f.start({ slug: "", name: "", description: "", body: "" });
  }
}
watch(() => props.slug, () => void load.run(init), { immediate: true });

const cancelTo = computed(() => (props.slug ? path(props.slug) : "/skills"));

function submit() {
  let slug = "";
  void f.submit(
    async (m, o) => {
      slug = props.slug ?? m.slug.trim();
      if (creating.value) await assertNewSlug(slug, (s) => found(() => get("/api/skills/{slug}", { params: { slug: s } })));
      await store.save(slug, buildPatch(creating.value ? null : toInput(o), toInput(m)));
    },
    () => router.push(path(slug)),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" class="space-y-4" data-test="skill-form" novalidate @submit.prevent="submit">
      <h1 class="text-2xl font-bold">{{ creating ? t("skills.new") : t("skills.edit", { name: f.original.value?.name }) }}</h1>
      <Field v-if="creating" :label="t('forms.slug')" :hint="t('forms.slugHint')" :error="f.fieldError('slug')" name="slug">
        <input v-model.trim="f.model.value.slug" class="input max-w-sm font-mono" data-test="slug" @input="touchSlug" />
      </Field>
      <Field :label="t('skills.name')" :error="f.fieldError('name')" name="name">
        <input v-model="f.model.value.name" class="input" maxlength="200" data-test="name" />
      </Field>
      <Field
        :label="t('skills.description')"
        :hint="t('skills.descriptionHint', { n: f.model.value.description.length, max: DESCRIPTION_MAX })"
        :error="f.fieldError('description')"
        name="description"
      >
        <input v-model="f.model.value.description" class="input" :maxlength="DESCRIPTION_MAX" data-test="description" />
      </Field>
      <Field :label="t('forms.body')" :error="f.fieldError('body')" name="body">
        <MarkdownEditor v-model="f.model.value.body" :label="t('forms.body')" :invalid="!!f.fieldError('body')" />
      </Field>
      <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="cancelTo" :dirty="f.dirty.value" />
    </form>
  </LoadState>
</template>
