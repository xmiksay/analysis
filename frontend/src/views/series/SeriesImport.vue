<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import { get } from "@/api/client";
import Field from "@/components/form/Field.vue";
import { asApiError, errorMessage, useAction } from "@/composables/useAction";
import { useUnsavedGuard } from "@/composables/useUnsavedGuard";
import { MAX_FILE_BYTES } from "@/content/attachments";
import { formatPointTime, seriesPath } from "@/content/series";
import { runBulk } from "@/forms/bulk";
import { found } from "@/forms/slug";
import { useSeriesStore } from "@/stores/series";
import { parseCsv } from "./csv";
import ImportPreview from "./ImportPreview.vue";
import { runImport, type ImportItem, type ImportResult } from "./importer";

/**
 * Points from a CSV (pasted or a file ≤ 50 MiB): parsed and previewed here (pasted text once typing pauses),
 * unknown series created on request, then written in batches of ≤ 10 000 points with a progress bar and a summary
 * per series. Leaving the page stops the import before its next request.
 */
const i18n = useI18n();
const { t, locale } = i18n;
const route = useRoute();
const store = useSeriesStore();
const check = useAction();
const running = ref(false);
useUnsavedGuard(running);

/** Pasted text is parsed this long after the last change (a large paste is not parsed per keystroke). */
const PARSE_DELAY = 300;

const prefill = typeof route.query.series === "string" ? route.query.series : "";
/** The textarea's text. */
const text = ref(/^[a-z0-9-]+$/.test(prefill) ? `date,${prefill}\n` : "");
/** The text parsed: the textarea's after `PARSE_DELAY`, or a file's (not put into the textarea, it may be large). */
const source = ref(text.value);
const fileName = ref("");
const fileError = ref("");
const parsed = computed(() => (source.value.trim() ? parseCsv(source.value) : null));
let timer: ReturnType<typeof setTimeout> | undefined;
watch(text, (v) => {
  clearTimeout(timer);
  timer = setTimeout(() => (source.value = v), PARSE_DELAY);
});
const pending = computed(() => !fileName.value && text.value !== source.value);

/** Per column: the series exists (`undefined`: not checked yet). */
const known = ref<Record<string, boolean>>({});
/** Per unknown column: create the series (default) or skip the column. */
const create = ref<Record<string, boolean>>({});
const results = ref<ImportResult[] | null>(null);
const progress = ref({ done: 0, total: 0 });

watch(
  () => parsed.value?.slugs.join(",") ?? "",
  () =>
    void check.run(async () => {
      const slugs = parsed.value?.slugs ?? [];
      const missing = slugs.filter((s) => known.value[s] === undefined);
      const summary = await runBulk(missing, async (slug) => {
        const exists = await found(() => get("/api/series/{slug}", { params: { slug } }));
        known.value = { ...known.value, [slug]: exists };
        return "done";
      });
      if (summary.failed[0]) throw summary.failed[0].error;
    }),
  // Also for the header a link prefilled (`?series=`): its rows may follow under the same header.
  { immediate: true },
);

async function onFile(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  results.value = null;
  fileError.value = "";
  if (file.size > MAX_FILE_BYTES) {
    fileError.value = t("seriesImport.tooLarge");
    input.value = "";
    return;
  }
  clearTimeout(timer);
  source.value = await file.text();
  fileName.value = file.name;
}

function paste() {
  clearTimeout(timer);
  fileName.value = "";
  text.value = "";
  source.value = "";
  results.value = null;
}

const items = computed<ImportItem[]>(() => {
  const p = parsed.value;
  if (!p) return [];
  return p.slugs
    .filter((s) => known.value[s] || (known.value[s] === false && create.value[s] !== false))
    .map((slug) => ({ slug, create: !known.value[slug], points: p.points[slug] ?? [] }));
});
const total = computed(() => items.value.reduce((n, i) => n + i.points.length, 0));
const canImport = computed(
  () =>
    !!parsed.value &&
    !parsed.value.errors.length &&
    !check.busy.value &&
    !pending.value &&
    parsed.value.slugs.every((s) => known.value[s] !== undefined) &&
    items.value.length > 0 &&
    !running.value,
);

/** Aborted when the page goes away: the import stops before its next request. */
let controller: AbortController | null = null;
onBeforeUnmount(() => {
  clearTimeout(timer);
  controller?.abort();
});

async function start() {
  if (!canImport.value) return;
  running.value = true;
  results.value = null;
  progress.value = { done: 0, total: total.value };
  const mine = (controller = new AbortController());
  try {
    const out = await runImport(
      items.value,
      { create: (slug) => store.create({ slug, name: slug }), write: (slug, batch) => store.writePoints(slug, batch) },
      (done, all) => (progress.value = { done, total: all }),
      mine.signal,
    );
    if (mine.signal.aborted) return;
    results.value = out;
    for (const r of out) if (r.created || r.existed) known.value = { ...known.value, [r.slug]: true };
  } finally {
    running.value = false;
  }
}

const n = (v: number) => v.toLocaleString(locale.value);
function resultText(r: ImportResult): string {
  const parts = [t("seriesImport.written", { n: n(r.written), created: n(r.newPoints) })];
  if (r.created) parts.unshift(t("seriesImport.created"));
  if (r.existed) parts.unshift(t("seriesImport.existed"));
  if (r.pointCount !== null) parts.push(t("series.count", { n: n(r.pointCount) }));
  return parts.join(" · ");
}

function failure(r: ImportResult): string {
  const message = errorMessage(asApiError(r.error), i18n);
  if (!r.point) return message;
  return t("seriesImport.refused", { ts: formatPointTime(r.point.ts), value: n(r.point.value), message });
}
</script>

<template>
  <section class="space-y-6">
    <header class="space-y-2">
      <h1 class="text-2xl font-bold">{{ t("seriesImport.title") }}</h1>
      <p class="text-sm text-slate-500">{{ t("seriesImport.intro") }}</p>
      <pre class="rounded bg-slate-100 p-2 text-xs dark:bg-slate-900">date,cnb-eur,cnb-usd
2026-01-02,24.275,22.120
2026-01-05T14:30:00+01:00,24.310,</pre>
    </header>
    <fieldset class="space-y-3" :disabled="running">
      <Field v-slot="{ control }" :label="t('seriesImport.file')" :error="fileError" name="file">
        <input v-bind="control" type="file" accept=".csv,text/csv,text/plain" class="text-sm" data-test="file" @change="onFile" />
      </Field>
      <p v-if="fileName" class="flex flex-wrap items-center gap-2 text-sm" data-test="file-name">
        {{ t("seriesImport.fromFile", { name: fileName }) }}
        <button type="button" class="btn" data-test="paste" @click="paste">{{ t("seriesImport.pasteInstead") }}</button>
      </p>
      <Field v-else v-slot="{ control }" :label="t('seriesImport.paste')" name="text">
        <textarea v-bind="control" v-model="text" rows="10" class="input font-mono text-xs" spellcheck="false" data-test="text"></textarea>
      </Field>
    </fieldset>
    <p v-if="check.message.value" class="error" role="alert">{{ check.message.value }}</p>
    <ImportPreview v-if="parsed" v-model:create="create" :parsed="parsed" :known="known" />
    <div v-if="parsed" class="flex flex-wrap items-center gap-3">
      <button type="button" class="btn-primary" :disabled="!canImport" data-test="start" @click="start">
        {{ t("seriesImport.start", { n: total.toLocaleString(locale), series: items.length }) }}
      </button>
      <span v-if="parsed.errors.length" class="text-sm text-slate-500">{{ t("seriesImport.fixFirst") }}</span>
    </div>
    <div v-if="running || results" class="space-y-1" data-test="progress">
      <progress class="w-full max-w-md" :value="progress.done" :max="progress.total || 1" :aria-label="t('seriesImport.progress')"></progress>
      <p class="text-sm tabular-nums" role="status">
        {{ t("seriesImport.progressText", { done: progress.done.toLocaleString(locale), total: progress.total.toLocaleString(locale) }) }}
      </p>
    </div>
    <section v-if="results" class="space-y-2" data-test="results">
      <h2 class="text-lg font-semibold">{{ t("seriesImport.results") }}</h2>
      <ul class="space-y-1 text-sm">
        <li v-for="r in results" :key="r.slug" :data-test="`result-${r.slug}`">
          <RouterLink v-if="r.created || r.written || !r.error" :to="seriesPath(r.slug)" class="link font-mono">{{ r.slug }}</RouterLink>
          <code v-else>{{ r.slug }}</code>: {{ resultText(r) }}
          <span v-if="r.error" class="error block" data-test="result-error">{{ failure(r) }}</span>
        </li>
      </ul>
    </section>
  </section>
</template>
