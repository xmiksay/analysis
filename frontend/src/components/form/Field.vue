<script setup lang="ts">
/** A labelled form field with its hint and its error (from `useForm().fieldError`). */
defineProps<{ label: string; error?: string; hint?: string; name?: string }>();
</script>

<template>
  <div class="flex flex-col gap-1 text-sm" :data-test="name ? `field-${name}` : undefined">
    <span class="font-medium">{{ label }}</span>
    <slot />
    <span v-if="hint" class="text-xs text-slate-500">{{ hint }}</span>
    <span v-if="error" class="error" role="alert" data-test="field-error">{{ error }}</span>
  </div>
</template>
