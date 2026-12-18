<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import { useNoticeStore } from "@/stores/notice";

/** The last save's warnings (and a merged create), on the page the form went to; dismissed by the user or by leaving the page. */
const { t, te } = useI18n();
const route = useRoute();
const store = useNoticeStore();

const visible = computed(
  () => store.path !== null && store.path === route.path && (store.warnings.length > 0 || store.existed),
);

function text(field: string, code: string, value: string): string {
  const f = te(`warnings.fields.${field}`) ? t(`warnings.fields.${field}`) : field;
  return te(`warnings.${code}`) ? t(`warnings.${code}`, { field: f, value }) : `${f}: ${code} ${value}`;
}

watch(
  () => route.path,
  (path) => {
    if (store.path !== null && path !== store.path) store.dismiss();
  },
);
</script>

<template>
  <div
    v-if="visible"
    role="status"
    class="mb-4 space-y-1 rounded border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900 dark:border-amber-800 dark:bg-amber-950 dark:text-amber-200"
    data-test="save-notice"
  >
    <div class="flex items-start gap-2">
      <p class="flex-1 font-medium">{{ store.warnings.length ? t("warnings.title") : t("common.saved") }}</p>
      <button type="button" class="btn px-2 py-0" :aria-label="t('common.close')" data-test="notice-dismiss" @click="store.dismiss()">×</button>
    </div>
    <p v-if="store.existed" data-test="notice-existed">{{ t("warnings.existed") }}</p>
    <ul v-if="store.warnings.length" class="list-disc pl-5">
      <li v-for="(w, i) in store.warnings" :key="i" data-test="warning">{{ text(w.field, w.code, w.value) }}</li>
    </ul>
  </div>
</template>
