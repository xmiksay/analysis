<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import { get } from "@/api/client";
import type { Series, SeriesInput, SeriesPolarity } from "@/api/types";
import LoadState from "@/components/content/LoadState.vue";
import MarkdownEditor from "@/components/editor/MarkdownEditor.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import TopicCheckboxes from "@/components/form/TopicCheckboxes.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { connectorInput, connectorModel, type ConnectorModel } from "@/content/connectors";
import { seriesPath } from "@/content/series";
import { buildPatch, isEmptyPatch } from "@/forms/patch";
import { assertNewSlug, found, slugify } from "@/forms/slug";
import { useNoticeStore } from "@/stores/notice";
import { useSeriesStore } from "@/stores/series";
import ConnectorFields from "./ConnectorFields.vue";

/** Creates a series (no `slug`) or edits its metadata and connector: a merge write of the changed fields only. */
const props = defineProps<{ slug?: string }>();
const { t } = useI18n();
const router = useRouter();
const store = useSeriesStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<Model>();

type Model = {
  slug: string;
  name: string;
  unit: string;
  description: string;
  topics: string[];
  pinned: boolean;
  polarity: SeriesPolarity;
  connector: ConnectorModel;
};
/** docs/api/series.md → Series. */
const UNIT_MAX = 40;
const POLARITIES: readonly SeriesPolarity[] = ["neutral", "up_good", "up_bad"];
const DESCRIPTION_MAX = 2000;

const creating = computed(() => !props.slug);
const toModel = (s: Series): Model => ({
  slug: s.slug,
  name: s.name,
  unit: s.unit,
  description: s.description,
  topics: [...s.topics],
  pinned: s.pinned,
  polarity: s.polarity,
  connector: connectorModel(s.connector),
});
// `connector` is sent whole when it changed (the server replaces the stored one).
const toInput = (m: Model): SeriesInput => ({
  name: m.name,
  unit: m.unit,
  description: m.description,
  topics: [...m.topics].sort(),
  pinned: m.pinned,
  polarity: m.polarity,
  connector: connectorInput(m.connector),
});

let slugTouched = false;
const touchSlug = () => (slugTouched = true);
watch(
  () => f.model.value?.name,
  (name) => {
    if (creating.value && !slugTouched && f.model.value && name !== undefined) f.model.value.slug = slugify(name);
  },
);

async function init(): Promise<void> {
  const slug = props.slug;
  if (slug) {
    await store.loadDetail(slug);
    const detail = store.detail;
    // Another record was opened meanwhile: its own init fills the form.
    if (slug !== props.slug || detail?.slug !== slug) return;
    f.start(toModel(detail));
  } else {
    f.start({ slug: "", name: "", unit: "", description: "", topics: [], pinned: false, polarity: "neutral", connector: connectorModel(null) });
  }
}
watch(() => props.slug, () => void load.run(init), { immediate: true });

const cancelTo = computed(() => (props.slug ? seriesPath(props.slug) : "/series"));

function submit() {
  let slug = "";
  void f.submit(
    async (m, o) => {
      slug = props.slug ?? m.slug.trim();
      const isNew = creating.value;
      const body = buildPatch(isNew ? null : toInput(o), toInput(m));
      if (!isNew && isEmptyPatch(body)) return;
      if (isNew) await assertNewSlug(slug, (s) => found(() => get("/api/series/{slug}", { params: { slug: s } })));
      const { created } = await store.save(slug, body);
      notice.show(seriesPath(slug), [], isNew && !created);
    },
    () => router.push(seriesPath(slug)),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" data-test="series-form" novalidate @submit.prevent="submit">
      <fieldset class="space-y-4" :disabled="f.busy.value">
        <h1 class="text-2xl font-bold">{{ creating ? t("series.new") : t("series.edit", { name: f.original.value?.name }) }}</h1>
        <Field v-if="creating" v-slot="{ control }" :label="t('forms.slug')" :hint="t('forms.slugHint')" :error="f.fieldError('slug')" name="slug">
          <input v-bind="control" v-model.trim="f.model.value.slug" class="input max-w-sm font-mono" data-test="slug" @input="touchSlug" />
        </Field>
        <Field v-slot="{ control }" :label="t('series.name')" :error="f.fieldError('name')" name="name">
          <input v-bind="control" v-model="f.model.value.name" class="input" maxlength="200" data-test="name" />
        </Field>
        <Field v-slot="{ control }" :label="t('series.unit')" :hint="t('series.unitHint')" :error="f.fieldError('unit')" name="unit">
          <input v-bind="control" v-model="f.model.value.unit" class="input max-w-xs" :maxlength="UNIT_MAX" data-test="unit" />
        </Field>
        <Field v-slot="{ control }" :label="t('series.polarity')" :hint="t('series.polarityHint')" :error="f.fieldError('polarity')" name="polarity">
          <select v-bind="control" v-model="f.model.value.polarity" class="input max-w-xs" data-test="polarity">
            <option v-for="p in POLARITIES" :key="p" :value="p">{{ t(`series.polarities.${p}`) }}</option>
          </select>
        </Field>
        <Field :label="t('series.topics')" :error="f.fieldError('topics')" name="topics">
          <TopicCheckboxes v-model="f.model.value.topics" />
        </Field>
        <label class="flex items-center gap-2 text-sm">
          <input v-model="f.model.value.pinned" type="checkbox" data-test="pinned" />
          {{ t("markets.pin") }}
        </label>
        <Field
          :label="t('series.description')"
          :hint="t('series.descriptionHint', { n: f.model.value.description.length, max: DESCRIPTION_MAX })"
          :error="f.fieldError('description')"
          name="description"
        >
          <MarkdownEditor
            v-model="f.model.value.description"
            :label="t('series.description')"
            :rows="6"
            :invalid="!!f.fieldError('description')"
            :disabled="f.busy.value"
          />
        </Field>
        <ConnectorFields v-model="f.model.value.connector" :allow-none="!f.original.value?.connector.kind" :field-error="f.fieldError" />
        <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="cancelTo" :dirty="f.dirty.value" />
      </fieldset>
    </form>
  </LoadState>
</template>
