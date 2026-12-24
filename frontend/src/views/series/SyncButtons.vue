<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import { useI18n } from "vue-i18n";
import ConfirmButton from "@/components/ConfirmButton.vue";
import { useAction } from "@/composables/useAction";
import { SYNC_REFRESH_MS } from "@/content/connectors";
import { useSeriesStore } from "@/stores/series";

/**
 * Sync now (the last 10 days) and Backfill (10 years, confirmed) of the series' connector: the run is in the
 * background, so the series is read again once after `SYNC_REFRESH_MS`; the section's refresh shows later outcomes.
 */
const props = defineProps<{ slug: string }>();
const { t } = useI18n();
const store = useSeriesStore();
const action = useAction();
const queued = ref<"sync" | "backfill" | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

async function start(backfill: boolean) {
  queued.value = null;
  clearTimeout(timer);
  const slug = props.slug;
  const ok = await action.run(() => store.sync(slug, backfill));
  if (!ok) return;
  queued.value = backfill ? "backfill" : "sync";
  timer = setTimeout(() => void refresh(slug), SYNC_REFRESH_MS);
}

/** Reads the series again; a finished run redraws its charts and reloads its points. */
async function refresh(slug: string) {
  const before = store.detail?.slug === slug ? store.detail.sync?.synced_at : undefined;
  await store.loadDetail(slug).catch(() => undefined);
  const after = store.detail?.slug === slug ? store.detail.sync?.synced_at : undefined;
  if (after && after !== before) {
    store.changed(slug);
    await store.loadPoints(slug).catch(() => undefined);
  }
}

onBeforeUnmount(() => clearTimeout(timer));
</script>

<template>
  <div class="flex flex-wrap items-center gap-2" data-test="sync-buttons">
    <button type="button" class="btn" :disabled="action.busy.value" data-test="sync" @click="start(false)">{{ t("connector.sync") }}</button>
    <ConfirmButton :message="t('connector.confirmBackfill')" :danger="false" :disabled="action.busy.value" data-test="backfill" @confirm="start(true)">
      {{ t("connector.backfill") }}
    </ConfirmButton>
    <p v-if="queued" class="w-full text-sm" role="status" data-test="sync-queued">{{ t(`connector.queued.${queued}`) }}</p>
    <p v-if="action.message.value" class="error w-full" role="alert" data-test="sync-error">{{ action.message.value }}</p>
  </div>
</template>
