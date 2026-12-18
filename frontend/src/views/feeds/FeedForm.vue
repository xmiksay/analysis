<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import type { FeedView } from "@/api/types";
import Field from "@/components/form/Field.vue";
import { useEditForm } from "@/composables/useEditForm";
import { useFeedsStore } from "@/stores/feeds";
import { useNoticeStore } from "@/stores/notice";
import { FEED_ARTICLES, feedBody, newFeed, toModel, type FeedModel } from "./model";

/** Creates a feed (no `feed`) or edits one, inline on the feeds page; the URL is the key. */
const props = defineProps<{ feed?: FeedView }>();
const emit = defineEmits<{ done: [feed: FeedView | null]; cancel: [] }>();
const { t } = useI18n();
const route = useRoute();
const store = useFeedsStore();
const notice = useNoticeStore();
const f = useEditForm<FeedModel>();

const creating = computed(() => !props.feed);

// Keyed by the id: a reload of the list (another feed polled) hands in a new object of the same feed, which
// must not reset unsaved edits; the edit stays a diff against the feed as it was when the form opened.
watch(
  () => props.feed?.id,
  () => f.start(props.feed ? toModel(props.feed) : newFeed()),
  { immediate: true },
);

function submit() {
  let saved: FeedView | null = null;
  void f.submit(
    async (m, o) => {
      const isNew = creating.value;
      const body = feedBody(isNew ? null : o, m);
      if (!body) return;
      const result = await store.save(body);
      saved = result.saved;
      notice.show(route.path, [], isNew && !result.created);
    },
    () => emit("done", saved),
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
    data-test="feed-form"
    novalidate
    @submit.prevent="submit"
  >
    <fieldset class="space-y-3" :disabled="f.busy.value">
      <h2 class="text-lg font-semibold">{{ creating ? t("feeds.new") : t("feeds.edit", { name: feed?.title || feed?.url }) }}</h2>
      <Field v-if="creating" v-slot="{ control }" :label="t('feeds.url')" :hint="t('feeds.urlHint')" :error="f.fieldError('url')" name="url">
        <input v-bind="control" v-model.trim="f.model.value.url" type="url" class="input" data-test="url" />
      </Field>
      <Field v-slot="{ control }" :label="t('forms.title')" :hint="t('feeds.titleHint')" :error="f.fieldError('title')" name="title">
        <input v-bind="control" v-model="f.model.value.title" class="input" maxlength="500" data-test="title" />
      </Field>
      <div class="grid gap-3 sm:grid-cols-2">
        <Field
          v-slot="{ control }"
          :label="t('feeds.interval')"
          :hint="t('feeds.intervalHint')"
          :error="f.fieldError('poll_interval_minutes')"
          name="poll_interval_minutes"
        >
          <input v-bind="control" v-model.number="f.model.value.interval" type="number" min="5" max="1440" class="input max-w-32" data-test="interval" />
        </Field>
        <Field v-slot="{ control }" :label="t('feeds.articles')" :hint="t(`feedArticles.explain.${f.model.value.articles}`)" :error="f.fieldError('articles')" name="articles">
          <select v-bind="control" v-model="f.model.value.articles" class="input" data-test="articles">
            <option v-for="a in FEED_ARTICLES" :key="a" :value="a">{{ t(`feedArticles.${a}`) }}</option>
          </select>
        </Field>
      </div>
      <label class="flex items-start gap-2 text-sm">
        <input v-model="f.model.value.enabled" type="checkbox" class="mt-1" data-test="enabled" />
        <span>
          <span class="font-medium">{{ t("feeds.enabled") }}</span>
          <span class="block text-xs text-slate-500">{{ t("feeds.enabledHint") }}</span>
        </span>
      </label>
      <div class="flex flex-wrap items-center gap-3">
        <button type="submit" class="btn-primary" :disabled="f.busy.value" data-test="save">{{ t("common.save") }}</button>
        <button type="button" class="btn" data-test="cancel" @click="cancel">{{ t("common.cancel") }}</button>
        <p v-if="f.formMessage.value" class="error" role="alert" data-test="form-error">{{ f.formMessage.value }}</p>
      </div>
    </fieldset>
  </form>
</template>
