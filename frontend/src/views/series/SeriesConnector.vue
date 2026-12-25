<script setup lang="ts">
import { computed, useId } from "vue";
import { useI18n } from "vue-i18n";
import type { Series } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Badge from "@/components/content/Badge.vue";
import { useAction } from "@/composables/useAction";
import { paramList } from "@/content/connectors";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useSeriesStore } from "@/stores/series";
import SyncButtons from "./SyncButtons.vue";

/**
 * The series' connector (docs/api/series.md → Connectors): kind, params, transform, the source's credit and the
 * sync state. Editors sync, backfill, change it (the series form) or remove it (confirmed; the points stay).
 */
const props = defineProps<{ series: Series }>();
const { t, locale } = useI18n();
const store = useSeriesStore();
const context = useContextStore();
const id = useId();
const remove = useAction();
const refresh = useAction();

const c = computed(() => props.series.connector ?? null);
const sync = computed(() => props.series.sync ?? null);
// The key is set in the space settings (admins): the error links there.
const keyFailed = computed(() => sync.value?.error === "key_missing" || sync.value?.error === "key_unreadable");
const at = (iso: string | null | undefined) => (iso ? formatDate(iso, locale.value) : "–");

async function onRemove() {
  const slug = props.series.slug;
  // The charts lose the source's credit: drawn again.
  if (await remove.run(() => store.save(slug, { connector: null }))) store.changed(slug);
}
const onRefresh = () => void refresh.run(() => store.reloadSynced(props.series.slug, store.syncedAt(props.series.slug)));
</script>

<template>
  <section class="space-y-3" data-test="connector" :aria-labelledby="`${id}-h`">
    <div class="flex flex-wrap items-baseline gap-2">
      <h2 :id="`${id}-h`" class="mr-auto text-lg font-semibold">{{ t("connector.title") }}</h2>
      <template v-if="context.can('editor')">
        <RouterLink :to="`/series/${series.slug}/edit`" class="btn" data-test="connector-edit">
          {{ c ? t("connector.change") : t("connector.set") }}
        </RouterLink>
        <ConfirmButton v-if="c" :message="t('connector.confirmRemove')" :disabled="remove.busy.value" data-test="connector-remove" @confirm="onRemove">
          {{ t("connector.remove") }}
        </ConfirmButton>
      </template>
    </div>
    <p v-if="remove.message.value" class="error" role="alert">{{ remove.message.value }}</p>
    <p v-if="!c" class="text-sm text-slate-500" data-test="no-connector">{{ t("connector.absent") }}</p>
    <template v-else>
      <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm" data-test="connector-info">
        <dt class="text-slate-500">{{ t("connector.kind") }}</dt>
        <dd data-test="kind">{{ t(`connector.kinds.${c.kind}`) }} <code class="text-xs text-slate-500">{{ c.kind }}</code></dd>
        <template v-for="[name, value] in paramList(c)" :key="name">
          <dt class="text-slate-500">{{ t(`connector.params.${name}`) }}</dt>
          <dd class="font-mono" :data-test="`param-${name}`">{{ value }}</dd>
        </template>
        <dt class="text-slate-500">{{ t("connector.transform") }}</dt>
        <dd data-test="transform">{{ t(`connector.transforms.${c.transform}`) }}</dd>
        <template v-if="series.attribution">
          <dt class="text-slate-500">{{ t("connector.source") }}</dt>
          <dd data-test="attribution">
            <a v-if="series.attribution.url" :href="series.attribution.url" target="_blank" rel="noopener noreferrer nofollow" class="underline">
              {{ series.attribution.text }}
            </a>
            <template v-else>{{ series.attribution.text }}</template>
          </dd>
        </template>
      </dl>
      <div v-if="sync" class="space-y-2" data-test="sync-state">
        <div class="flex flex-wrap items-baseline gap-2 text-sm">
          <h3 class="font-semibold">{{ t("connector.syncTitle") }}</h3>
          <Badge v-if="sync.in_progress" tone="blue" data-test="in-progress">{{ t("connector.inProgress") }}</Badge>
          <Badge v-if="sync.backfill" tone="amber" data-test="backfill-pending">{{ t("connector.backfillPending") }}</Badge>
          <Badge v-if="sync.error" tone="red" data-test="failed">{{ t("connector.failed") }}</Badge>
          <Badge v-else-if="sync.synced_at" tone="green">{{ t("connector.ok") }}</Badge>
          <button type="button" class="btn ml-auto px-2 py-0.5 text-xs" :disabled="refresh.busy.value" data-test="refresh" @click="onRefresh">
            {{ t("common.refresh") }}
          </button>
        </div>
        <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
          <dt class="text-slate-500">{{ t("connector.syncedAt") }}</dt>
          <dd data-test="synced-at">{{ at(sync.synced_at) }}</dd>
          <template v-if="sync.synced_at">
            <dt class="text-slate-500">{{ t("connector.pointsWritten") }}</dt>
            <dd class="tabular-nums" data-test="points-written">{{ (sync.points ?? 0).toLocaleString(locale) }}</dd>
          </template>
          <template v-if="sync.error">
            <dt class="text-slate-500">{{ t("connector.error") }}</dt>
            <dd class="error font-mono" data-test="sync-error-text">{{ sync.error }}</dd>
            <template v-if="keyFailed && context.can('admin')">
              <dt class="sr-only">{{ t("connector.keyLink") }}</dt>
              <dd class="col-start-2">
                <RouterLink to="/settings?tab=connectors" class="underline" data-test="key-link">{{ t("connector.keyLink") }}</RouterLink>
              </dd>
            </template>
          </template>
          <dt class="text-slate-500">{{ t("connector.dueAt") }}</dt>
          <dd data-test="due-at">{{ at(sync.due_at) }}</dd>
        </dl>
        <p v-if="refresh.message.value" class="error" role="alert">{{ refresh.message.value }}</p>
      </div>
      <SyncButtons v-if="context.can('editor')" :slug="series.slug" />
    </template>
  </section>
</template>
