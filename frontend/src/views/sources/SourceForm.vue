<script setup lang="ts">
import { computed, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import LoadState from "@/components/content/LoadState.vue";
import Field from "@/components/form/Field.vue";
import FormActions from "@/components/form/FormActions.vue";
import { useAction } from "@/composables/useAction";
import { useEditForm } from "@/composables/useEditForm";
import { isEmptyPatch } from "@/forms/patch";
import { useNoticeStore } from "@/stores/notice";
import { useSourcesStore } from "@/stores/sources";
import { isDefault, SOURCE_DEFAULTS, SOURCE_IMAGES, SOURCE_RELEVANCES, sourceBody, toModel, type SourceField, type SourceModel } from "./model";
import ResetDefault from "./ResetDefault.vue";
import SelectorList from "./SelectorList.vue";

/** Edits a domain's source record (a domain without one starts from the defaults; saving creates it). */
const props = defineProps<{ domain: string }>();
const { t } = useI18n();
const router = useRouter();
const store = useSourcesStore();
const notice = useNoticeStore();
const load = useAction();
const f = useEditForm<SourceModel>();
/** Fields the user reset to their default: sent as `null` while they stay there. */
const resets = reactive(new Set<SourceField>());
/** The domain had a record when the form opened. */
const configured = ref(false);

async function init(): Promise<void> {
  const domain = props.domain;
  await store.loadDetail(domain);
  const detail = store.detail;
  // Another record was opened meanwhile: its own init fills the form.
  if (domain !== props.domain || !detail) return;
  // A typed domain (`www.`, case, IDN) is edited under its normalized name, the one the API answers with.
  if (detail.domain !== domain) {
    await router.replace({ name: "source-edit", params: { domain: detail.domain } });
    return;
  }
  configured.value = detail.configured;
  resets.clear();
  f.start(toModel(detail));
}
watch(() => props.domain, () => void load.run(init), { immediate: true });

const path = computed(() => `/sources/${props.domain}`);
const changed = (field: SourceField) => !!f.model.value && !isDefault(f.model.value, field);

function reset(field: SourceField) {
  const m = f.model.value;
  if (!m) return;
  (m as Record<SourceField, unknown>)[field] = structuredClone(SOURCE_DEFAULTS[field]);
  resets.add(field);
}

function submit() {
  void f.submit(
    async (m, o) => {
      const body = sourceBody(o, m, resets);
      if (isEmptyPatch(body)) return;
      const { created } = await store.save(props.domain, body);
      // A 200 for a domain without a record: someone created it meanwhile, these values were merged into it.
      notice.show(path.value, [], !configured.value && !created);
    },
    () => router.push(path.value),
  );
}
</script>

<template>
  <LoadState :action="load" :ready="!!f.model.value">
    <form v-if="f.model.value" data-test="source-form" novalidate @submit.prevent="submit">
      <fieldset class="space-y-4" :disabled="f.busy.value">
        <h1 class="text-2xl font-bold">{{ t("sources.edit", { domain }) }}</h1>
        <p v-if="!configured" class="text-sm text-slate-500" data-test="defaults">{{ t("sources.notConfigured") }}</p>

        <Field v-slot="{ control }" :label="t('sources.relevance')" :hint="t('sources.relevanceHint')" :error="f.fieldError('relevance')" name="relevance">
          <select v-bind="control" v-model="f.model.value.relevance" class="input max-w-xs" data-test="relevance">
            <option v-for="r in SOURCE_RELEVANCES" :key="r" :value="r">{{ t(`sourceRelevance.${r}`) }}</option>
          </select>
          <ResetDefault v-if="changed('relevance')" data-test="reset-relevance" @reset="reset('relevance')" />
        </Field>

        <Field :label="t('sources.images')" :error="f.fieldError('images')" name="images">
          <label v-for="i in SOURCE_IMAGES" :key="i" class="flex items-start gap-2">
            <input v-model="f.model.value.images" type="radio" :value="i" class="mt-1" :data-test="`images-${i}`" />
            <span>
              <span class="font-medium">{{ t(`sources.imagesMode.${i}`) }}</span>
              <span class="block text-xs text-slate-500">{{ t(`sources.imagesExplain.${i}`) }}</span>
            </span>
          </label>
          <ResetDefault v-if="changed('images')" data-test="reset-images" @reset="reset('images')" />
        </Field>

        <Field :label="t('sources.fetching')" name="fetching">
          <label class="flex items-start gap-2">
            <input v-model="f.model.value.fetch_articles" type="checkbox" class="mt-1" data-test="fetch-articles" />
            <span>
              <span class="font-medium">{{ t("sources.fetchArticles") }}</span>
              <span class="block text-xs text-slate-500">{{ t("sources.fetchArticlesHint") }}</span>
            </span>
          </label>
          <ResetDefault v-if="changed('fetch_articles')" data-test="reset-fetch_articles" @reset="reset('fetch_articles')" />
          <label class="flex items-start gap-2">
            <input v-model="f.model.value.try_md_variant" type="checkbox" class="mt-1" data-test="try-md" />
            <span>
              <span class="font-medium">{{ t("sources.tryMd") }}</span>
              <span class="block text-xs text-slate-500">{{ t("sources.tryMdHint") }}</span>
            </span>
          </label>
          <ResetDefault v-if="changed('try_md_variant')" data-test="reset-try_md_variant" @reset="reset('try_md_variant')" />
        </Field>

        <Field :label="t('sources.include')" :hint="t('sources.includeHint')" name="include">
          <SelectorList v-model="f.model.value.include" name="include" :errors="f.fieldErrors('include')" />
          <ResetDefault v-if="changed('include')" data-test="reset-include" @reset="reset('include')" />
        </Field>
        <Field :label="t('sources.exclude')" :hint="t('sources.excludeHint')" name="exclude">
          <SelectorList v-model="f.model.value.exclude" name="exclude" :errors="f.fieldErrors('exclude')" />
          <ResetDefault v-if="changed('exclude')" data-test="reset-exclude" @reset="reset('exclude')" />
        </Field>

        <div class="grid gap-4 sm:grid-cols-2">
          <Field v-slot="{ control }" :label="t('sources.userAgent')" :hint="t('sources.userAgentHint')" :error="f.fieldError('user_agent')" name="user_agent">
            <input v-bind="control" v-model="f.model.value.user_agent" class="input font-mono" maxlength="200" data-test="user-agent" />
            <ResetDefault v-if="changed('user_agent')" data-test="reset-user_agent" @reset="reset('user_agent')" />
          </Field>
          <Field
            v-slot="{ control }"
            :label="t('sources.acceptLanguage')"
            :hint="t('sources.acceptLanguageHint')"
            :error="f.fieldError('accept_language')"
            name="accept_language"
          >
            <input v-bind="control" v-model="f.model.value.accept_language" class="input font-mono" maxlength="100" data-test="accept-language" />
            <ResetDefault v-if="changed('accept_language')" data-test="reset-accept_language" @reset="reset('accept_language')" />
          </Field>
        </div>

        <FormActions :busy="f.busy.value" :message="f.formMessage.value" :cancel-to="path" :dirty="f.dirty.value" />
      </fieldset>
    </form>
  </LoadState>
</template>
