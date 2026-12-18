<script setup lang="ts">
import { useI18n } from "vue-i18n";

/** "Reset to default" of one source field: the save then sends `null` for it. */
defineEmits<{ reset: [] }>();
const { t } = useI18n();
</script>

<template>
  <button type="button" class="self-start text-xs text-blue-700 underline dark:text-blue-400" @click="$emit('reset')">
    {{ t("sources.reset") }}
  </button>
</template>
