<script setup lang="ts">
import { useId } from "vue";
import { useI18n } from "vue-i18n";
import { MAX_SELECTORS } from "./model";

/** A list of CSS selectors (add / remove rows); `errors` by field path: `include` and `include[i]`. */
const model = defineModel<string[]>({ required: true });
defineProps<{ name: "include" | "exclude"; errors: Record<string, string> }>();
const { t } = useI18n();
const id = useId();

function add() {
  model.value = [...model.value, ""];
}
function removeAt(i: number) {
  model.value = model.value.filter((_, j) => j !== i);
}
function setAt(i: number, value: string) {
  model.value = model.value.map((s, j) => (j === i ? value : s));
}
</script>

<template>
  <div class="space-y-2" :data-test="`selectors-${name}`">
    <ol v-if="model.length" class="space-y-1">
      <li v-for="(s, i) in model" :key="i" :data-test="`selector-${i}`">
        <div class="flex items-center gap-2">
          <input
            :value="s"
            class="input min-w-0 flex-1 font-mono"
            maxlength="200"
            :aria-label="t('sources.selector', { n: i + 1 })"
            :aria-invalid="errors[`${name}[${i}]`] ? 'true' : undefined"
            :aria-describedby="errors[`${name}[${i}]`] ? `${id}-error-${i}` : undefined"
            data-test="selector"
            @input="setAt(i, ($event.target as HTMLInputElement).value)"
          />
          <button type="button" class="btn-danger px-2" :aria-label="t('forms.remove')" data-test="selector-remove" @click="removeAt(i)">×</button>
        </div>
        <p v-if="errors[`${name}[${i}]`]" :id="`${id}-error-${i}`" class="error" role="alert" data-test="selector-error">{{ errors[`${name}[${i}]`] }}</p>
      </li>
    </ol>
    <p v-if="errors[name]" class="error" role="alert" data-test="selectors-error">{{ errors[name] }}</p>
    <button type="button" class="btn" :disabled="model.length >= MAX_SELECTORS" data-test="selector-add" @click="add">
      {{ t("sources.addSelector") }}
    </button>
  </div>
</template>
