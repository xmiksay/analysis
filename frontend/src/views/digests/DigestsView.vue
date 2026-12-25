<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import DigestTimeline from "@/components/digests/DigestTimeline.vue";
import { useAction } from "@/composables/useAction";
import { useDigestsStore } from "@/stores/digests";

/** The run digests as a timeline by day, newest run first; older ones page in by their run. */
const { t } = useI18n();
const store = useDigestsStore();
const load = useAction();
const more = useAction();

onMounted(() => void load.run(store.load));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.digests") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <p v-if="load.message.value" data-test="error" class="error">{{ load.message.value }}</p>
    <DigestTimeline v-else :items="store.items" />
    <p v-if="!load.busy.value && !load.message.value && !store.items.length" class="text-slate-500" data-test="none">{{ t("digests.none") }}</p>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="more.run(store.more)">
      {{ t("digests.older") }}
    </button>
  </section>
</template>
