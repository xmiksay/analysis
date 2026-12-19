<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import type { ShareKind } from "@/api/types";
import { useAction } from "@/composables/useAction";
import { exportPdf } from "@/content/shares";
import ShareDialog from "./ShareDialog.vue";

/** A record's member actions: share it as a public link, download it as a PDF (its current version). */
const props = defineProps<{ kind: ShareKind; shareKey: string; title: string }>();
const { t } = useI18n();
const pdf = useAction();
const sharing = ref(false);

const onExport = () => pdf.run(() => exportPdf(props.kind, props.shareKey, props.title));
</script>

<template>
  <div class="flex flex-wrap items-center justify-end gap-2" data-test="share-actions">
    <button type="button" class="btn" aria-haspopup="dialog" :aria-expanded="sharing" data-test="share" @click="sharing = true">
      {{ t("shares.share") }}
    </button>
    <button type="button" class="btn" :disabled="pdf.busy.value" :aria-busy="pdf.busy.value" data-test="export-pdf" @click="onExport">
      {{ pdf.busy.value ? t("shares.exporting") : t("shares.exportPdf") }}
    </button>
    <p v-if="pdf.message.value" class="error w-full text-right" role="alert" data-test="export-error">{{ pdf.message.value }}</p>
    <ShareDialog v-if="sharing" :kind="kind" :share-key="shareKey" :title="title" @close="sharing = false" />
  </div>
</template>
