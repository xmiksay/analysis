<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Backlinks from "@/components/content/Backlinks.vue";
import Badge from "@/components/content/Badge.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import TagChips from "@/components/content/TagChips.vue";
import { useAction } from "@/composables/useAction";
import { TONES } from "@/content/enums";
import { formatDate } from "@/format";
import { useAttachmentsStore } from "@/stores/attachments";
import { useContextStore } from "@/stores/context";
import { fileUrl, formatSize, isImage } from "@/content/attachments";

const props = defineProps<{ id: string }>();
const { t, locale } = useI18n();
const store = useAttachmentsStore();
const context = useContextStore();
const router = useRouter();
const load = useAction();
const act = useAction();

const a = computed(() => (store.detail?.id === props.id ? store.detail : null));
/** A document keeps only its markdown; an image (or a legacy attachment) still has its file. */
const hasFile = computed(() => !!a.value && !a.value.file_deleted_at);

async function open(): Promise<void> {
  act.reset();
  await load.run(() => store.loadDetail(props.id));
}

async function onDelete(): Promise<void> {
  if (await act.run(() => store.remove(props.id))) await router.push("/attachments");
}

watch(() => props.id, () => void open(), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!a">
    <article v-if="a" class="space-y-6">
      <DetailHeader :title="a.title">
        <template v-if="context.can('editor')" #actions>
          <RouterLink :to="`/attachments/${a.id}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <ConfirmButton :message="t('attachments.confirmDelete', { title: a.title })" :disabled="act.busy.value" data-test="delete" @confirm="onDelete">
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="act.message.value" class="error w-full" role="alert" data-test="action-error">{{ act.message.value }}</p>
        </template>
        <span class="break-all" data-test="filename">{{ a.filename }}</span>
        <span>{{ a.content_type }}</span>
        <span>{{ formatSize(a.size, locale) }}</span>
        <span>{{ t(`attachments.source.${a.source}`) }}</span>
        <span>{{ t("attachments.addedBy", { who: a.created_by.label, at: formatDate(a.created_at, locale) }) }}</span>
        <a v-if="a.origin_url" :href="a.origin_url" target="_blank" rel="noopener noreferrer nofollow" class="link break-all" data-test="origin">
          {{ t("attachments.origin") }} ↗
        </a>
        <a v-if="hasFile" :href="fileUrl(a.id)" class="link" download data-test="download">{{ t("attachments.downloadFile") }}</a>
        <span v-else data-test="markdown-only">{{ t("attachments.markdownOnly") }}</span>
      </DetailHeader>

      <TagChips :tags="a.tags" />

      <img
        v-if="hasFile && isImage(a.content_type)"
        :src="fileUrl(a.id)"
        :alt="a.title"
        class="max-h-[70vh] max-w-full rounded border border-slate-200 dark:border-slate-800"
        data-test="image"
      />

      <section v-if="a.description" class="space-y-2" data-test="description">
        <h2 class="text-lg font-semibold">{{ t("attachments.description") }}</h2>
        <Markdown :source="a.description" :linked-news="a.linked_news" :cross-links="a.cross_links" />
      </section>

      <section v-if="a.extract_status !== 'none'" class="space-y-2" data-test="extraction">
        <div class="flex flex-wrap items-center gap-2">
          <h2 class="text-lg font-semibold">{{ t("attachments.extracted") }}</h2>
          <Badge :tone="TONES.extractStatus[a.extract_status]" data-test="extract-status">
            {{ t(`attachments.extractStatus.${a.extract_status}`) }}
          </Badge>
          <span v-if="a.markdown_total != null" class="text-xs text-slate-500" data-test="markdown-total">
            {{ t("attachments.characters", { n: a.markdown_total.toLocaleString(locale) }) }}
          </span>
        </div>
        <p v-if="a.extract_status === 'failed' && a.extract_error" class="error" data-test="extract-error">{{ a.extract_error }}</p>
        <Markdown v-if="a.markdown" :source="a.markdown" :linked-news="a.linked_news" :figures="a.id" data-test="markdown" />
      </section>

      <Backlinks :backlinks="a.backlinks" :total="a.backlinks_total" />
    </article>
  </LoadState>
</template>
