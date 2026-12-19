<script setup lang="ts">
import { computed, useId } from "vue";
import { useI18n } from "vue-i18n";
import { dayKey } from "@/format";
import { EXPIRY_CHOICES, type ExpiryChoice } from "@/content/shares";
import { useNow } from "@/composables/useNow";

/** A share's expiry: 7 / 30 / 90 days, a custom day (valid through it), or never. */
const choice = defineModel<ExpiryChoice>({ required: true });
const day = defineModel<string>("day", { default: "" });
defineProps<{ disabled?: boolean }>();
const { t } = useI18n();
const id = useId();
const now = useNow();
/** The earliest day: today (valid until its end). */
const today = computed(() => dayKey(new Date(now.value).toISOString()));
</script>

<template>
  <div class="flex flex-wrap items-end gap-3 text-sm" data-test="expiry">
    <label :for="`${id}-choice`" class="flex flex-col gap-1">
      <span class="font-medium">{{ t("shares.expiry") }}</span>
      <select :id="`${id}-choice`" v-model="choice" class="input" :disabled="disabled" data-test="expiry-choice">
        <option v-for="c in EXPIRY_CHOICES" :key="c" :value="c">{{ t(`shares.expiryChoice.${c}`) }}</option>
      </select>
    </label>
    <label v-if="choice === 'custom'" :for="`${id}-day`" class="flex flex-col gap-1">
      <span class="font-medium">{{ t("shares.expiryDay") }}</span>
      <input :id="`${id}-day`" v-model="day" type="date" class="input" :min="today" required :disabled="disabled" data-test="expiry-day" />
    </label>
  </div>
</template>
