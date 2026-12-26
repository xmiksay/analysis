<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Visibility } from "@/api/types";
import { useAction } from "@/composables/useAction";
import { baseOrigin } from "@/host";
import { useContextStore } from "@/stores/context";
import { useSharingStore } from "@/stores/sharing";

const DESCRIPTION_MAX = 500;
const VISIBILITIES: Visibility[] = ["private", "public"];

/** Visibility, indexing, sharing news and the directory description (`PUT /api/sharing`). */
const { t } = useI18n();
const context = useContextStore();
const store = useSharingStore();
const { busy, message, run } = useAction();

const visibility = ref<Visibility>(context.space?.visibility ?? "private");
const indexable = ref(context.space?.indexable ?? false);
const shareNews = ref(context.space?.share_news ?? false);
const description = ref(context.space?.description ?? "");
const done = ref(false);

const publicUrl = computed(() => `${baseOrigin(window.location)}/p/${context.space?.slug ?? ""}/`);

async function submit() {
  done.value = await run(() =>
    store.save({ visibility: visibility.value, indexable: indexable.value, share_news: shareNews.value, description: description.value.trim() }),
  );
}
</script>

<template>
  <form class="space-y-4" data-test="visibility-form" @submit.prevent="submit" @input="done = false">
    <fieldset class="space-y-3">
      <legend class="font-semibold">{{ t("sharing.visibility") }}</legend>
      <label v-for="v in VISIBILITIES" :key="v" class="flex gap-2 text-sm">
        <input v-model="visibility" type="radio" name="visibility" :value="v" :data-test="`visibility-${v}`" class="mt-1" />
        <span>
          <span class="font-semibold">{{ t(`sharing.visibilities.${v}`) }}</span>
          <span class="block text-slate-500">{{ t(`sharing.explain.${v}`, { url: publicUrl }) }}</span>
        </span>
      </label>
    </fieldset>

    <label class="flex gap-2 text-sm">
      <input v-model="indexable" type="checkbox" data-test="indexable" class="mt-1" />
      <span>
        <span class="font-semibold">{{ t("sharing.indexable") }}</span>
        <span class="block text-slate-500">{{ t("sharing.indexableHint") }}</span>
        <span v-if="visibility === 'private'" class="block text-amber-700 dark:text-amber-300" data-test="indexable-private">
          {{ t("sharing.indexableOnlyPublic") }}
        </span>
      </span>
    </label>

    <label class="flex gap-2 text-sm">
      <input v-model="shareNews" type="checkbox" data-test="share-news" class="mt-1" />
      <span>
        <span class="font-semibold">{{ t("sharing.shareNews") }}</span>
        <span class="block text-slate-500">{{ t("sharing.shareNewsHint") }}</span>
      </span>
    </label>

    <label class="flex flex-col gap-1 text-sm">
      <span class="font-semibold">{{ t("sharing.description") }}</span>
      <input v-model="description" :maxlength="DESCRIPTION_MAX" class="input max-w-2xl" data-test="description" />
      <span class="text-slate-500">{{ t("sharing.descriptionHint", { n: description.length }) }}</span>
    </label>

    <button type="submit" class="btn-primary" :disabled="busy">{{ t("common.save") }}</button>
    <p v-if="message" data-test="error" class="error">{{ message }}</p>
    <p v-else-if="done" class="text-sm text-emerald-700 dark:text-emerald-400">{{ t("common.saved") }}</p>
  </form>
</template>
