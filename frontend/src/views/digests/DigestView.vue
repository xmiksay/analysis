<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Backlinks from "@/components/content/Backlinks.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import DigestContent from "@/components/digests/DigestContent.vue";
import { useAction } from "@/composables/useAction";
import { sameRun } from "@/content/digests";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useDigestsStore } from "@/stores/digests";

/** A run digest: its text, frozen markets table, links and backlinks. Written by the agent only; editors may delete it. */
const props = defineProps<{ run: string }>();
const { t, locale } = useI18n();
const store = useDigestsStore();
const context = useContextStore();
const router = useRouter();
const load = useAction();
const remove = useAction();

const d = computed(() => (store.detail && sameRun(store.detail.run, props.run) ? store.detail : null));

async function onDelete() {
  if (await remove.run(() => store.remove(props.run))) await router.push("/digests");
}

watch(() => props.run, (run) => void load.run(() => store.loadDetail(run)), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!d">
    <article v-if="d" class="space-y-6">
      <DetailHeader :title="d.title">
        <template v-if="context.can('editor')" #actions>
          <ConfirmButton :message="t('digests.confirmDelete', { title: d.title })" :disabled="remove.busy.value" data-test="delete" @confirm="onDelete">
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="remove.message.value" class="error w-full" role="alert">{{ remove.message.value }}</p>
        </template>
        <time :datetime="d.run" data-test="run">{{ t("digests.run", { at: formatDate(d.run, locale) }) }}</time>
        <span v-if="d.updated_at !== d.created_at">{{ t("content.updated", { at: formatDate(d.updated_at, locale) }) }}</span>
      </DetailHeader>
      <DigestContent :digest="d" />
      <Backlinks :backlinks="d.backlinks" :total="d.backlinks_total" />
    </article>
  </LoadState>
</template>
