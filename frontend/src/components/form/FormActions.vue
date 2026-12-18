<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { RouteLocationRaw } from "vue-router";

/** Save + cancel of a form, and its overall error. */
defineProps<{ busy: boolean; message: string; cancelTo: RouteLocationRaw; dirty?: boolean }>();
const { t } = useI18n();
</script>

<template>
  <div class="flex flex-wrap items-center gap-3 border-t border-slate-200 pt-4 dark:border-slate-800">
    <button type="submit" class="btn-primary" :disabled="busy" data-test="save">{{ t("common.save") }}</button>
    <RouterLink :to="cancelTo" class="btn" data-test="cancel">{{ t("common.cancel") }}</RouterLink>
    <span v-if="dirty" class="text-xs text-slate-500" data-test="dirty">{{ t("forms.unsavedMark") }}</span>
    <p v-if="message" class="error" role="alert" data-test="form-error">{{ message }}</p>
  </div>
</template>
