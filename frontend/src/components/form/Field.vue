<script setup lang="ts">
import { computed, useId } from "vue";

/**
 * A labelled form field with its hint and its error (from `useForm().fieldError`). A native control binds the
 * slot's `control` (`v-slot="{ control }"`, `v-bind="control"`): its id for the `<label for>`, the hint and error
 * as its description, `aria-invalid`. A composite widget (chips, checkboxes, the markdown editor) is named by
 * the group instead.
 */
const props = defineProps<{ label: string; error?: string; hint?: string; name?: string }>();
const id = useId();

const describedby = computed(
  () => [props.hint ? `${id}-hint` : "", props.error ? `${id}-error` : ""].filter(Boolean).join(" ") || undefined,
);
const control = computed(() => ({
  id,
  "aria-describedby": describedby.value,
  "aria-invalid": props.error ? ("true" as const) : undefined,
}));
</script>

<template>
  <div
    class="flex flex-col gap-1 text-sm"
    role="group"
    :aria-labelledby="`${id}-label`"
    :aria-describedby="describedby"
    :data-test="name ? `field-${name}` : undefined"
  >
    <label :id="`${id}-label`" :for="id" class="font-medium">{{ label }}</label>
    <slot :control="control" />
    <span v-if="hint" :id="`${id}-hint`" class="text-xs text-slate-500">{{ hint }}</span>
    <span v-if="error" :id="`${id}-error`" class="error" role="alert" data-test="field-error">{{ error }}</span>
  </div>
</template>
