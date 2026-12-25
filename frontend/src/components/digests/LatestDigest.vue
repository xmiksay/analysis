<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import Markdown from "@/components/content/Markdown.vue";
import { useAction } from "@/composables/useAction";
import { digestPath } from "@/content/links";
import { formatDate } from "@/format";
import { useDashboardStore } from "@/stores/dashboard";

/** The dashboard's latest run digest: title, run time, summary; nothing without one. A failed read shows its error. */
const { t, locale } = useI18n();
const store = useDashboardStore();
const load = useAction();

onMounted(() => void load.run(store.loadLatestDigest));
</script>

<template>
  <section v-if="load.message.value" class="space-y-3" data-test="latest-digest">
    <h2 class="text-lg font-semibold">{{ t("digests.latest") }}</h2>
    <p class="error" data-test="digest-error">{{ load.message.value }}</p>
  </section>
  <section v-else-if="store.latestDigest" class="space-y-2" data-test="latest-digest">
    <h2 class="text-lg font-semibold">{{ t("digests.latest") }}</h2>
    <p><RouterLink :to="digestPath(store.latestDigest.run)" class="font-medium hover:underline" data-test="title">{{ store.latestDigest.title }}</RouterLink></p>
    <p class="text-xs text-slate-500" data-test="run">{{ t("digests.run", { at: formatDate(store.latestDigest.run, locale) }) }}</p>
    <Markdown v-if="store.latestDigest.summary" :source="store.latestDigest.summary" class="prose-sm" data-test="summary" />
    <p><RouterLink to="/digests" class="link text-sm" data-test="all-digests">{{ t("digests.all") }}</RouterLink></p>
  </section>
</template>
