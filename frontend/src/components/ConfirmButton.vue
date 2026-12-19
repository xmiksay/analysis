<script setup lang="ts">
import { nextTick, ref } from "vue";
import { useI18n } from "vue-i18n";

/**
 * A button that asks first: a modal `<dialog>` with the `message`; `confirm` is emitted only on yes.
 * The dialog is shown with `showModal` where the browser has it (focus trap, Esc closes), else as an open dialog.
 */
const props = withDefaults(
  defineProps<{
    message: string;
    confirmLabel?: string;
    disabled?: boolean;
    danger?: boolean;
    /** The id of what the button acts on, for its accessible description (repeated buttons). */
    describedby?: string;
  }>(),
  {
    confirmLabel: "",
    disabled: false,
    danger: true,
    describedby: undefined,
  },
);
const emit = defineEmits<{ confirm: [] }>();
const { t } = useI18n();

const open = ref(false);
const dialog = ref<HTMLDialogElement | null>(null);

async function ask() {
  open.value = true;
  await nextTick();
  const d = dialog.value;
  if (d && typeof d.showModal === "function" && !d.open) d.showModal();
}

function close(yes: boolean) {
  if (dialog.value?.open && typeof dialog.value.close === "function") dialog.value.close();
  open.value = false;
  if (yes) emit("confirm");
}
</script>

<template>
  <span class="contents">
    <button type="button" :class="danger ? 'btn-danger' : 'btn'" :disabled="props.disabled" :aria-describedby="describedby" data-test="confirm-open" @click="ask">
      <slot />
    </button>
    <dialog
      v-if="open"
      ref="dialog"
      class="m-auto w-full max-w-md space-y-4 rounded bg-white p-6 text-slate-900 shadow backdrop:bg-black/40 dark:bg-slate-900 dark:text-slate-100"
      data-test="confirm-dialog"
      @cancel.prevent="close(false)"
    >
      <p class="text-sm" data-test="confirm-message">{{ message }}</p>
      <div class="flex justify-end gap-2">
        <button type="button" class="btn" data-test="confirm-no" @click="close(false)">{{ t("common.cancel") }}</button>
        <button type="button" :class="danger ? 'btn-danger' : 'btn-primary'" data-test="confirm-yes" @click="close(true)">
          {{ confirmLabel || t("common.confirm") }}
        </button>
      </div>
    </dialog>
  </span>
</template>
