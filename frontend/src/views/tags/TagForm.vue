<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import type { Tag, TagInput } from "@/api/types";
import Field from "@/components/form/Field.vue";
import { useEditForm } from "@/composables/useEditForm";
import { buildPatch, isEmptyPatch } from "@/forms/patch";
import { assertNewSlug, slugify } from "@/forms/slug";
import { useNoticeStore } from "@/stores/notice";
import { useTagsStore } from "@/stores/tags";

/** Creates a tag (no `tag`) or edits one, inline on the tags page. */
const props = defineProps<{ tag?: Tag }>();
const emit = defineEmits<{ done: [tag: Tag]; cancel: [] }>();
const { t } = useI18n();
const route = useRoute();
const store = useTagsStore();
const notice = useNoticeStore();
const f = useEditForm<Model>();

type Model = { slug: string; name: string; description: string; color: string };
const DEFAULT_COLOR = "#64748b";

const creating = computed(() => !props.tag);
const toInput = (m: Model): TagInput => ({ name: m.name, description: m.description, color: m.color });

let slugTouched = false;
const touchSlug = () => (slugTouched = true);
watch(
  () => f.model.value?.name,
  (name) => {
    if (creating.value && !slugTouched && f.model.value && name !== undefined) f.model.value.slug = slugify(name, 40);
  },
);

watch(
  () => props.tag,
  (tag) => f.start(tag ? { slug: tag.slug, name: tag.name, description: tag.description, color: tag.color } : { slug: "", name: "", description: "", color: DEFAULT_COLOR }),
  { immediate: true },
);

function submit() {
  let saved: Tag | null = null;
  void f.submit(
    async (m, o) => {
      const slug = props.tag?.slug ?? m.slug.trim();
      const isNew = creating.value;
      const body = buildPatch(isNew ? null : toInput(o), toInput(m));
      if (!isNew && isEmptyPatch(body)) {
        saved = props.tag ?? null;
        return;
      }
      if (isNew) await assertNewSlug(slug, (s) => store.bySlug.has(s));
      const result = await store.save(slug, body);
      saved = result.saved;
      notice.show(route.path, [], isNew && !result.created);
    },
    () => saved && emit("done", saved),
  );
}

function cancel() {
  if (!f.dirty.value || window.confirm(t("forms.unsaved"))) emit("cancel");
}
</script>

<template>
  <form
    v-if="f.model.value"
    class="space-y-3 rounded border border-slate-200 p-4 dark:border-slate-800"
    data-test="tag-form"
    novalidate
    @submit.prevent="submit"
  >
    <fieldset class="space-y-3" :disabled="f.busy.value">
      <h2 class="text-lg font-semibold">{{ creating ? t("tags.new") : t("tags.edit", { name: tag?.name }) }}</h2>
      <div class="grid gap-3 sm:grid-cols-[1fr_1fr_auto]">
        <Field v-if="creating" v-slot="{ control }" :label="t('forms.slug')" :hint="t('forms.slugHint')" :error="f.fieldError('slug')" name="slug">
          <input v-bind="control" v-model.trim="f.model.value.slug" class="input font-mono" maxlength="40" data-test="slug" @input="touchSlug" />
        </Field>
        <Field v-slot="{ control }" :label="t('tags.name')" :error="f.fieldError('name')" name="name">
          <input v-bind="control" v-model="f.model.value.name" class="input" maxlength="80" data-test="name" />
        </Field>
        <Field v-slot="{ control }" :label="t('tags.color')" :error="f.fieldError('color')" name="color">
          <span class="flex items-center gap-2">
            <input v-bind="control" v-model="f.model.value.color" type="color" class="h-8 w-12 cursor-pointer rounded border border-slate-300 dark:border-slate-700" data-test="color" />
            <code class="text-xs">{{ f.model.value.color }}</code>
          </span>
        </Field>
      </div>
      <Field v-slot="{ control }" :label="t('tags.description')" :hint="t('tags.descriptionHint')" :error="f.fieldError('description')" name="description">
        <textarea v-bind="control" v-model="f.model.value.description" rows="3" class="input" data-test="description"></textarea>
      </Field>
      <div class="flex flex-wrap items-center gap-3">
        <button type="submit" class="btn-primary" :disabled="f.busy.value" data-test="save">{{ t("common.save") }}</button>
        <button type="button" class="btn" data-test="cancel" @click="cancel">{{ t("common.cancel") }}</button>
        <p v-if="f.formMessage.value" class="error" role="alert" data-test="form-error">{{ f.formMessage.value }}</p>
      </div>
    </fieldset>
  </form>
</template>
