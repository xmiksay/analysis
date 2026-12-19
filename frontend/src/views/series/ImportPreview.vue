<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { CsvError, ParsedCsv } from "./csv";

/**
 * What a parsed CSV would write: per column its points and whether the series exists (unknown ones: create or
 * skip, `create` is the choice), the first rows, every error by line.
 */
const props = defineProps<{ parsed: ParsedCsv; known: Record<string, boolean> }>();
const create = defineModel<Record<string, boolean>>("create", { required: true });
const { t, locale } = useI18n();

/** Errors listed at most; the rest is a count. */
const SHOWN = 50;
const shownErrors = computed(() => props.parsed.errors.slice(0, SHOWN));

function errorText(e: CsvError): string {
  const what = t(`seriesImport.errors.${e.code}`, { text: e.text ?? "", column: e.column ?? "" });
  return e.column ? `${t("seriesImport.line", { n: e.line })} · ${e.column}: ${what}` : `${t("seriesImport.line", { n: e.line })}: ${what}`;
}

const setCreate = (slug: string, on: boolean) => (create.value = { ...create.value, [slug]: on });
</script>

<template>
  <div class="space-y-4" data-test="import-preview">
    <p class="text-sm text-slate-500" data-test="summary">
      {{ t("seriesImport.summary", { rows: parsed.rows.toLocaleString(locale), columns: parsed.slugs.length, separator: parsed.separator }) }}
    </p>
    <div v-if="parsed.errors.length" class="space-y-1" role="alert" data-test="csv-errors">
      <p class="error font-medium">{{ t("seriesImport.hasErrors", { n: parsed.errors.length }) }}</p>
      <ul class="list-disc pl-5 text-sm">
        <li v-for="(e, i) in shownErrors" :key="i" data-test="csv-error">{{ errorText(e) }}</li>
      </ul>
      <p v-if="parsed.errors.length > SHOWN" class="text-sm text-slate-500">{{ t("seriesImport.moreErrors", { n: parsed.errors.length - SHOWN }) }}</p>
    </div>
    <table v-if="parsed.slugs.length" class="text-left text-sm" data-test="columns">
      <thead class="text-slate-500">
        <tr>
          <th scope="col" class="py-1 pr-4">{{ t("seriesImport.series") }}</th>
          <th scope="col" class="py-1 pr-4 text-right">{{ t("seriesImport.points") }}</th>
          <th scope="col" class="py-1">{{ t("seriesImport.state") }}</th>
        </tr>
      </thead>
      <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
        <tr v-for="slug in parsed.slugs" :key="slug" :data-test="`column-${slug}`">
          <td class="py-1 pr-4"><code>{{ slug }}</code></td>
          <td class="py-1 pr-4 text-right tabular-nums">{{ (parsed.points[slug]?.length ?? 0).toLocaleString(locale) }}</td>
          <td class="py-1">
            <span v-if="known[slug] === undefined" class="text-slate-500">{{ t("common.loading") }}</span>
            <span v-else-if="known[slug]" data-test="exists">{{ t("seriesImport.exists") }}</span>
            <span v-else class="flex flex-wrap gap-3" role="radiogroup" :aria-label="t('seriesImport.unknown', { slug })" data-test="unknown">
              <label class="flex items-center gap-1">
                <input type="radio" :name="`create-${slug}`" :checked="create[slug] !== false" data-test="create" @change="setCreate(slug, true)" />
                {{ t("seriesImport.create") }}
              </label>
              <label class="flex items-center gap-1">
                <input type="radio" :name="`create-${slug}`" :checked="create[slug] === false" data-test="skip" @change="setCreate(slug, false)" />
                {{ t("seriesImport.skip") }}
              </label>
            </span>
          </td>
        </tr>
      </tbody>
    </table>
    <div v-if="parsed.sample.length" class="overflow-x-auto">
      <table class="text-left text-sm tabular-nums" data-test="sample">
        <caption class="pb-1 text-left text-xs text-slate-500">{{ t("seriesImport.sample", { n: parsed.sample.length }) }}</caption>
        <thead class="text-slate-500">
          <tr>
            <th scope="col" class="py-1 pr-4">{{ t("seriesImport.line", { n: "#" }) }}</th>
            <th scope="col" class="py-1 pr-4">date</th>
            <th v-for="slug in parsed.slugs" :key="slug" scope="col" class="py-1 pr-4 font-mono">{{ slug }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="row in parsed.sample" :key="row.line">
            <td class="py-0.5 pr-4 text-slate-500">{{ row.line }}</td>
            <td class="py-0.5 pr-4">{{ row.date }}</td>
            <td v-for="(cell, c) in row.cells" :key="c" class="py-0.5 pr-4">{{ cell }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
