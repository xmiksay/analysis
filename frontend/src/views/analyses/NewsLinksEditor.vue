<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import { newsIdOf, type NewsLink } from "./model";

/** The news that triggered the analysis: remove, or add one by its id or link (`/news/{id}`). */
const model = defineModel<NewsLink[]>({ required: true });
const { t } = useI18n();
const input = ref("");
const invalid = ref(false);

function add() {
  const id = newsIdOf(input.value);
  invalid.value = !id;
  if (!id) return;
  if (!model.value.some((n) => n.id === id)) model.value = [...model.value, { id, title: "" }];
  input.value = "";
}
</script>

<template>
  <div class="space-y-2" data-test="news-editor">
    <ul v-if="model.length" class="space-y-1">
      <li v-for="n in model" :key="n.id" class="flex items-center gap-2" :data-test="`news-${n.id}`">
        <RouterLink :to="`/news/${n.id}`" class="link min-w-0 flex-1 truncate" target="_blank">{{ n.title || n.id }}</RouterLink>
        <button
          type="button"
          class="btn-danger px-2"
          :aria-label="t('forms.remove')"
          data-test="news-remove"
          @click="model = model.filter((x) => x.id !== n.id)"
        >
          ×
        </button>
      </li>
    </ul>
    <div class="flex flex-wrap gap-2">
      <input
        v-model="input"
        class="input min-w-64 flex-1"
        :placeholder="t('analyses.newsAddHint')"
        :aria-label="t('analyses.newsAdd')"
        data-test="news-input"
        @keydown.enter.prevent="add"
        @input="invalid = false"
      />
      <button type="button" class="btn" data-test="news-add" @click="add">{{ t("analyses.newsAdd") }}</button>
    </div>
    <p v-if="invalid" class="error" role="alert" data-test="news-invalid">{{ t("analyses.newsInvalid") }}</p>
  </div>
</template>
