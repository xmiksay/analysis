<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import LatestDigest from "@/components/digests/LatestDigest.vue";
import MarketsWidget from "@/components/markets/MarketsWidget.vue";
import { useNow } from "@/composables/useNow";

/**
 * The installed app's start page (docs/plan/digests.md → E), phone first: today's date, the latest run digest and the
 * pinned series with their last value and 1d change — the dashboard's widgets, the markets one compact.
 */
const { t, locale } = useI18n();
const now = useNow();
const today = computed(() => new Date(now.value).toLocaleDateString(locale.value, { dateStyle: "full" }));
</script>

<template>
  <section class="mx-auto max-w-xl space-y-8">
    <header>
      <h1 class="text-2xl font-bold">{{ t("nav.today") }}</h1>
      <p class="text-sm text-slate-500" data-test="date">{{ today }}</p>
    </header>
    <LatestDigest />
    <MarketsWidget compact />
    <p><RouterLink to="/" class="link text-sm" data-test="dashboard-link">{{ t("today.dashboard") }}</RouterLink></p>
  </section>
</template>
