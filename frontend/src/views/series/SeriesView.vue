<script setup lang="ts">
import { computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRouter } from "vue-router";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Backlinks from "@/components/content/Backlinks.vue";
import DetailHeader from "@/components/content/DetailHeader.vue";
import LoadState from "@/components/content/LoadState.vue";
import Markdown from "@/components/content/Markdown.vue";
import TopicLinks from "@/components/content/TopicLinks.vue";
import { useAction } from "@/composables/useAction";
import { formatPoint, hasOhlc } from "@/content/series";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useSeriesStore } from "@/stores/series";
import DeletePoints from "./DeletePoints.vue";
import PointsTable from "./PointsTable.vue";
import SeriesChart from "./SeriesChart.vue";
import SeriesConnector from "./SeriesConnector.vue";

/** A series: its metadata, connector, chart, points; editors edit, sync, import, delete a period or the whole series. */
const props = defineProps<{ slug: string }>();
const { t, locale } = useI18n();
const store = useSeriesStore();
const context = useContextStore();
const router = useRouter();
const load = useAction();
const remove = useAction();

const s = computed(() => (store.detail?.slug === props.slug ? store.detail : null));
const revision = computed(() => store.revisions[props.slug] ?? 0);

async function onDelete() {
  if (await remove.run(() => store.remove(props.slug))) await router.push("/series");
}

watch(() => props.slug, (slug) => void load.run(() => store.loadDetail(slug)), { immediate: true });
</script>

<template>
  <LoadState :action="load" :ready="!!s">
    <article v-if="s" class="space-y-6">
      <DetailHeader :title="s.name">
        <template v-if="context.can('editor')" #actions>
          <RouterLink :to="`/series/${slug}/edit`" class="btn" data-test="edit">{{ t("common.edit") }}</RouterLink>
          <RouterLink :to="{ path: '/import/series', query: { series: slug } }" class="btn" data-test="import">{{ t("series.import") }}</RouterLink>
          <ConfirmButton
            :message="t('series.confirmDelete', { name: s.name, n: s.point_count })"
            :disabled="remove.busy.value"
            data-test="delete"
            @confirm="onDelete"
          >
            {{ t("common.delete") }}
          </ConfirmButton>
          <p v-if="remove.message.value" class="error w-full" role="alert">{{ remove.message.value }}</p>
        </template>
        <code>{{ s.slug }}</code>
        <span v-if="s.unit" data-test="unit">{{ t("series.unitIs", { unit: s.unit }) }}</span>
        <span v-if="s.polarity !== 'neutral'" data-test="polarity">{{ t("series.polarityIs", { what: t(`series.polarities.${s.polarity}`) }) }}</span>
        <span data-test="count">{{ t("series.count", { n: s.point_count.toLocaleString(locale) }) }}</span>
        <span>{{ t("content.updated", { at: formatDate(s.updated_at, locale) }) }}</span>
      </DetailHeader>
      <dl v-if="s.first || s.last" class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm" data-test="range">
        <template v-if="s.first">
          <dt class="text-slate-500">{{ t("series.first") }}</dt>
          <dd class="tabular-nums">{{ formatPoint(s.first, locale, s.unit) }}</dd>
        </template>
        <template v-if="s.last">
          <dt class="text-slate-500">{{ t("series.last") }}</dt>
          <dd class="tabular-nums" data-test="last">{{ formatPoint(s.last, locale, s.unit) }}</dd>
        </template>
      </dl>
      <div v-if="s.topics.length" class="flex flex-wrap items-baseline gap-2 text-sm">
        <span class="text-slate-500">{{ t("series.topics") }}:</span>
        <TopicLinks :slugs="s.topics" />
      </div>
      <Markdown v-if="s.description" :source="s.description" data-test="description" />
      <SeriesConnector :series="s" />
      <SeriesChart :slug="slug" :unit="s.unit" :ohlc="hasOhlc(s.last)" :volume="s.last?.volume != null" :revision="revision" />
      <PointsTable :slug="slug" :unit="s.unit" />
      <DeletePoints v-if="context.can('editor')" :slug="slug" />
      <Backlinks :backlinks="s.backlinks" :total="s.backlinks_total" />
    </article>
  </LoadState>
</template>
