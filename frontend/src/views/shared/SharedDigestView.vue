<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import DetailHeader from "@/components/content/DetailHeader.vue";
import DigestContent from "@/components/digests/DigestContent.vue";
import { useAction } from "@/composables/useAction";
import { sameRun } from "@/content/digests";
import { formatDate } from "@/format";
import { useSharedStore } from "@/stores/shared";
import SharedLoad from "./SharedLoad.vue";

/** A followed space's run digest, read-only: only its shared links (overview pages, analyses not retracted). */
const props = defineProps<{ space: string; run: string }>();
const { t, locale } = useI18n();
const store = useSharedStore();
const load = useAction();

const space = computed(() => props.space.toLowerCase());
const d = computed(() => (store.digest?.space.slug === space.value && sameRun(store.digest.run, props.run) ? store.digest : null));

watch([space, () => props.run], ([s, run]) => void load.run(() => store.loadDigest(s, run)), { immediate: true });
</script>

<template>
  <SharedLoad :action="load" :ready="!!d">
    <article v-if="d" class="space-y-6">
      <DetailHeader :title="d.title">
        <time :datetime="d.run" data-test="run">{{ t("digests.run", { at: formatDate(d.run, locale) }) }}</time>
      </DetailHeader>
      <DigestContent :digest="d" :shared="space" />
    </article>
  </SharedLoad>
</template>
