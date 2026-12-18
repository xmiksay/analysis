<script setup lang="ts">
import { reactive, watch } from "vue";
import { useI18n } from "vue-i18n";

export interface FilterField {
  key: string;
  label: string;
  /** A select with these options (plus "any"); without them a text input. */
  options?: readonly { value: string; label: string }[];
  /** A select without the "any" option, defaulting to the first. */
  required?: boolean;
}

const props = defineProps<{ fields: readonly FilterField[]; modelValue: Partial<Record<string, string>> }>();
const emit = defineEmits<{ "update:modelValue": [value: Partial<Record<string, string>>] }>();
const { t } = useI18n();

/** Text inputs are drafts until submitted; selects apply at once. */
const draft = reactive<Record<string, string>>({});
watch(
  () => props.modelValue,
  (value) => {
    for (const f of props.fields) draft[f.key] = value[f.key] ?? (f.required ? f.options?.[0]?.value : "") ?? "";
  },
  { immediate: true },
);

const submit = () => emit("update:modelValue", { ...draft });
const clear = () => emit("update:modelValue", {});
</script>

<template>
  <form class="flex flex-wrap items-end gap-3 text-sm" data-test="filters" @submit.prevent="submit">
    <label v-for="f in fields" :key="f.key" class="flex flex-col gap-1">
      <span class="text-xs text-slate-500">{{ f.label }}</span>
      <select v-if="f.options" v-model="draft[f.key]" class="input" :data-test="`filter-${f.key}`" @change="submit">
        <option v-if="!f.required" value="">{{ t("filters.any") }}</option>
        <option v-for="o in f.options" :key="o.value" :value="o.value">{{ o.label }}</option>
      </select>
      <input v-else v-model="draft[f.key]" type="search" class="input" :data-test="`filter-${f.key}`" />
    </label>
    <button type="submit" class="btn-primary">{{ t("filters.apply") }}</button>
    <button type="button" class="btn" data-test="clear" @click="clear">{{ t("filters.clear") }}</button>
  </form>
</template>
