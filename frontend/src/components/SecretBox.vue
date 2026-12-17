<script setup lang="ts">
import CopyButton from "./CopyButton.vue";

/** A value the server shows only once, with a copy button. */
defineProps<{ value: string }>();
</script>

<template>
  <div class="flex items-center gap-2">
    <code data-test="secret" class="min-w-0 flex-1 break-all rounded bg-slate-100 px-2 py-1 text-sm dark:bg-slate-800">{{
      value
    }}</code>
    <CopyButton :text="value" />
  </div>
</template>
