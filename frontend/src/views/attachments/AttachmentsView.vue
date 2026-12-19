<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import Badge from "@/components/content/Badge.vue";
import FilterBar, { type FilterField } from "@/components/content/FilterBar.vue";
import TagChips from "@/components/content/TagChips.vue";
import { useAction } from "@/composables/useAction";
import { useFilterOptions } from "@/composables/useFilterOptions";
import { useQueryFilters } from "@/composables/useQueryFilters";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import { useAttachmentsStore, type AttachmentResult } from "@/stores/attachments";
import { useContextStore } from "@/stores/context";
import { useNoticeStore } from "@/stores/notice";
import AddAttachment from "@/components/attachments/AddAttachment.vue";
import { attachmentPath, formatSize } from "@/content/attachments";
import { ATTACHMENT_FILTERS, CONTENT_TYPE_FILTERS } from "./model";

/** The space's files, newest first; editors add them (upload or URL). */
const { t, locale } = useI18n();
const store = useAttachmentsStore();
const context = useContextStore();
const notice = useNoticeStore();
const router = useRouter();
const { filters, apply, onFilters } = useQueryFilters(ATTACHMENT_FILTERS);
const { tagOptions } = useFilterOptions();
const load = useAction();
const more = useAction();
const adding = ref(false);

const fields = computed<FilterField[]>(() => [
  { key: "q", label: t("filters.q") },
  { key: "tag", label: t("filters.tag"), options: tagOptions.value },
  {
    key: "content_type",
    label: t("attachments.contentType"),
    options: CONTENT_TYPE_FILTERS.map((c) => ({ value: c.value, label: t(`attachments.contentTypes.${c.key}`) })),
  },
]);

/** The new (or already stored) attachment opens; a `200` says it is the existing one, unchanged. */
async function onAdded({ saved, created }: AttachmentResult) {
  const to = attachmentPath(saved.id);
  notice.show(to, saved.warnings, !created, "attachments.existed");
  await router.push(to);
}

onFilters((f) => void load.run(() => store.load(f)));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.attachments") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
      <button v-if="context.can('editor')" type="button" class="btn ml-auto" :aria-expanded="adding" data-test="add" @click="adding = !adding">
        {{ t("attachments.add") }}
      </button>
    </header>
    <p class="text-sm text-slate-500">{{ t("attachments.intro") }}</p>
    <div v-if="adding && context.can('editor')" class="rounded border border-slate-200 p-4 dark:border-slate-800">
      <AddAttachment @done="onAdded" />
    </div>
    <FilterBar :fields="fields" :model-value="filters" @update:model-value="apply" />
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800" data-test="attachment-list">
      <li v-for="a in store.items" :key="a.id" class="space-y-1 py-3" :data-test="`attachment-${a.id}`">
        <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
          <RouterLink :to="attachmentPath(a.id)" class="font-medium hover:underline">{{ a.title }}</RouterLink>
          <Badge v-if="a.extract_status !== 'none'" :tone="TONES.extractStatus[a.extract_status]" data-test="extract-status">
            {{ t(`attachments.extractStatus.${a.extract_status}`) }}
          </Badge>
          <Badge v-if="a.file_deleted_at" tone="amber" data-test="file-deleted">{{ t("attachments.fileDeleted") }}</Badge>
        </div>
        <div class="flex flex-wrap gap-x-3 text-xs text-slate-500">
          <span class="break-all">{{ a.filename }}</span>
          <span>{{ a.content_type }}</span>
          <span>{{ formatSize(a.size, locale) }}</span>
          <span>{{ formatDate(a.created_at, locale) }}</span>
        </div>
        <TagChips :tags="a.tags" />
      </li>
    </ul>
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500">{{ t("attachments.none") }}</p>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="more.run(store.more)">
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
