<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { SourceRow } from "./model";

/** The ordered cited sources: url, title, published date; add, remove, move. `errors` by field path. */
const model = defineModel<SourceRow[]>({ required: true });
defineProps<{ errors: Record<string, string> }>();
const { t } = useI18n();

function add() {
  model.value = [...model.value, { url: "", title: "", date: "", at: null }];
}
function removeAt(i: number) {
  model.value = model.value.filter((_, j) => j !== i);
}
function move(i: number, dir: -1 | 1) {
  const list = [...model.value];
  [list[i], list[i + dir]] = [list[i + dir]!, list[i]!];
  model.value = list;
}
</script>

<template>
  <div class="space-y-2" data-test="sources-editor">
    <ol v-if="model.length" class="space-y-2">
      <li
        v-for="(s, i) in model"
        :key="i"
        class="space-y-1 rounded border border-slate-200 p-2 dark:border-slate-800"
        :data-test="`source-${i}`"
      >
        <div class="flex flex-wrap items-center gap-2">
          <span class="w-6 text-right text-xs text-slate-500">{{ i + 1 }}.</span>
          <input
            v-model="s.url"
            type="url"
            class="input min-w-48 flex-1"
            :placeholder="t('analyses.sourceUrl')"
            :aria-label="t('analyses.sourceUrl')"
            data-test="source-url"
          />
          <input
            v-model="s.title"
            class="input min-w-40 flex-1"
            :placeholder="t('analyses.sourceTitle')"
            :aria-label="t('analyses.sourceTitle')"
            data-test="source-title"
          />
          <input v-model="s.date" type="date" class="input" :aria-label="t('analyses.sourceDate')" data-test="source-date" />
          <button type="button" class="btn px-2" :aria-label="t('forms.moveUp')" :disabled="i === 0" data-test="source-up" @click="move(i, -1)">
            ↑
          </button>
          <button
            type="button"
            class="btn px-2"
            :aria-label="t('forms.moveDown')"
            :disabled="i === model.length - 1"
            data-test="source-down"
            @click="move(i, 1)"
          >
            ↓
          </button>
          <button type="button" class="btn-danger px-2" :aria-label="t('forms.remove')" data-test="source-remove" @click="removeAt(i)">
            ×
          </button>
        </div>
        <p v-for="field in ['url', 'title', 'published_at']" v-show="errors[`sources[${i}].${field}`]" :key="field" class="error pl-8" role="alert">
          {{ errors[`sources[${i}].${field}`] }}
        </p>
      </li>
    </ol>
    <p v-if="errors.sources" class="error" role="alert">{{ errors.sources }}</p>
    <button type="button" class="btn" data-test="source-add" @click="add">{{ t("analyses.addSource") }}</button>
  </div>
</template>
