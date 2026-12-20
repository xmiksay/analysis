<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { useAction } from "@/composables/useAction";
import SharedUnavailable from "./SharedUnavailable.vue";

/** `LoadState` of a reader view: a 404 is a record that is not (or no longer) shared. */
const props = defineProps<{ action: ReturnType<typeof useAction>; ready: boolean }>();
const { t } = useI18n();
const notFound = computed(() => props.action.error.value?.status === 404);
</script>

<template>
  <SharedUnavailable v-if="notFound" :message="t('shared.unavailableRecord')" />
  <p v-else-if="action.message.value" data-test="error" class="error">{{ action.message.value }}</p>
  <slot v-else-if="ready" />
  <p v-else-if="action.busy.value" data-test="loading" class="text-sm text-slate-500">{{ t("common.loading") }}</p>
</template>
