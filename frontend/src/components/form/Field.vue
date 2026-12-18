<script setup lang="ts">
import { computed, ref, useId } from "vue";

/**
 * A labelled form field with its hint and its error (from `useForm().fieldError`). A native control binds the
 * slot's `control` (`v-slot="{ control }"`, `v-bind="control"`): its id for the `<label for>`, the hint and error
 * as its description, `aria-invalid`. A composite widget (chips, checkboxes, the markdown editor) is named by
 * the group instead, its label a plain text (no `for` pointing at nothing).
 */
const props = defineProps<{ label: string; error?: string; hint?: string; name?: string }>();
const id = useId();

const describedby = computed(
  () => [props.hint ? `${id}-hint` : "", props.error ? `${id}-error` : ""].filter(Boolean).join(" ") || undefined,
);
/** A control bound the slot's `control`: only then is the label a `<label for>` (a composite group has no such id). */
const bound = ref(false);
const bind = (el: unknown) => (bound.value = el != null);
const control = computed(() => ({
  id,
  ref: bind,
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
    <label v-if="bound" :id="`${id}-label`" :for="id" class="font-medium">{{ label }}</label>
    <span v-else :id="`${id}-label`" class="font-medium" data-test="field-label">{{ label }}</span>
    <slot :control="control" />
    <span v-if="hint" :id="`${id}-hint`" class="text-xs text-slate-500">{{ hint }}</span>
    <span v-if="error" :id="`${id}-error`" class="error" role="alert" data-test="field-error">{{ error }}</span>
  </div>
</template>
