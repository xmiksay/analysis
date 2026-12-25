<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { DigestAnalysis, DigestPage, DigestSeries } from "@/api/types";
import Badge from "@/components/content/Badge.vue";
import { pageState } from "@/content/digests";
import { TONES } from "@/content/enums";
import { pagePath } from "@/content/links";
import { seriesPath } from "@/content/series";

/**
 * The records a digest links, resolved now: pages (with whether the version it names is still current), analyses,
 * series. A gone target is plain text marked unavailable. `shared`: a followed space's digest (reader routes, no series).
 */
const props = defineProps<{ pages: readonly DigestPage[]; analyses: readonly DigestAnalysis[]; series?: readonly DigestSeries[]; shared?: string }>();
const { t } = useI18n();

const base = (path: string) => (props.shared ? `/@${props.shared}${path}` : path);
const STATE_TONES = { gone: "slate", versionGone: "amber", outdated: "amber", current: "green" } as const;
</script>

<template>
  <section v-if="pages.length" class="space-y-2" data-test="digest-pages">
    <h2 class="text-lg font-semibold">{{ t("digests.pages") }}</h2>
    <ul class="space-y-1 text-sm">
      <li v-for="p in pages" :key="`${p.topic}/${p.page ?? ''}/${p.version_id}`" class="flex flex-wrap items-baseline gap-2" :data-test="`page-${p.topic}-${p.page ?? 'review'}`">
        <span v-if="p.kind === 'review'" class="text-xs text-slate-500">{{ t("linkKind.review") }}</span>
        <span v-if="pageState(p) === 'gone'" class="text-slate-500" data-test="gone">{{ p.page ? `${p.topic} / ${p.page}` : p.topic }}</span>
        <RouterLink v-else :to="base(pagePath(p.topic, p.page))" class="link">{{ p.title }}</RouterLink>
        <Badge v-if="pageState(p) !== 'current'" :tone="STATE_TONES[pageState(p)]" data-test="state">{{ t(`digests.pageState.${pageState(p)}`) }}</Badge>
      </li>
    </ul>
  </section>

  <section v-if="analyses.length" class="space-y-2" data-test="digest-analyses">
    <h2 class="text-lg font-semibold">{{ t("digests.analyses") }}</h2>
    <ul class="space-y-1 text-sm">
      <li v-for="a in analyses" :key="a.slug" class="flex flex-wrap items-baseline gap-2" :data-test="`analysis-${a.slug}`">
        <template v-if="a.title == null">
          <span class="text-slate-500" data-test="gone">{{ a.slug }}</span>
          <Badge>{{ t("digests.unavailable") }}</Badge>
        </template>
        <template v-else>
          <RouterLink :to="base(`/analyses/${a.slug}`)" class="link">{{ a.title }}</RouterLink>
          <Badge v-if="a.status" :tone="TONES.analysisStatus[a.status]" data-test="status">{{ t(`analysisStatus.${a.status}`) }}</Badge>
        </template>
      </li>
    </ul>
  </section>

  <section v-if="series?.length" class="space-y-2" data-test="digest-series">
    <h2 class="text-lg font-semibold">{{ t("digests.series") }}</h2>
    <ul class="space-y-1 text-sm">
      <li v-for="s in series" :key="s.slug" class="flex flex-wrap items-baseline gap-2" :data-test="`series-${s.slug}`">
        <template v-if="s.name == null">
          <span class="text-slate-500" data-test="gone">{{ s.slug }}</span>
          <Badge>{{ t("digests.unavailable") }}</Badge>
        </template>
        <RouterLink v-else :to="seriesPath(s.slug)" class="link">{{ s.name }}</RouterLink>
      </li>
    </ul>
  </section>
</template>
