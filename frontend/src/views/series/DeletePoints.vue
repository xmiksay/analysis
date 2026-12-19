<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import ConfirmButton from "@/components/ConfirmButton.vue";
import Field from "@/components/form/Field.vue";
import { useAction } from "@/composables/useAction";
import { useSeriesStore } from "@/stores/series";

/**
 * Deletes the points of a period (bounds inclusive; a date, an RFC 3339 time or a relative `-30d`; an empty bound
 * is open, one of them required), after a confirmation.
 */
const props = defineProps<{ slug: string }>();
const { t, te } = useI18n();
const store = useSeriesStore();
const form = useAction();
const from = ref("");
const to = ref("");
const deleted = ref<number | null>(null);

/** A bound's reason in this form's words (`errors.fields.from` is the e-mail sender's). */
function boundError(field: "from" | "to"): string {
  const reason = form.error.value?.fields[field];
  if (!reason) return "";
  const key = `series.periodErrors.${field}_${reason}`;
  return te(key) ? t(key) : t("errors.reasons.invalid");
}
const message = computed(() => (form.error.value?.fields.from || form.error.value?.fields.to ? "" : form.message.value));

const period = computed(() => `${from.value.trim() || "…"} – ${to.value.trim() || "…"}`);

async function onConfirm() {
  deleted.value = null;
  await form.run(async () => {
    deleted.value = (await store.deletePoints(props.slug, from.value.trim(), to.value.trim())).deleted;
    // The counts and the points table: the server's answer is all that changed.
    await Promise.all([store.loadDetail(props.slug), store.loadPoints(props.slug)]);
  });
}
</script>

<template>
  <section class="space-y-3" data-test="delete-points">
    <h2 class="text-lg font-semibold">{{ t("series.deleteRange") }}</h2>
    <p class="text-sm text-slate-500">{{ t("series.deleteRangeHint") }}</p>
    <fieldset class="flex flex-wrap items-start gap-3" :disabled="form.busy.value">
      <Field v-slot="{ control }" :label="t('series.from')" :error="boundError('from')" name="from">
        <input v-bind="control" v-model="from" class="input font-mono" placeholder="2020-01-01" data-test="from" />
      </Field>
      <Field v-slot="{ control }" :label="t('series.to')" :error="boundError('to')" name="to">
        <input v-bind="control" v-model="to" class="input font-mono" placeholder="-30d" data-test="to" />
      </Field>
      <div class="pt-6">
        <ConfirmButton :message="t('series.confirmDeleteRange', { period })" :disabled="form.busy.value || (!from.trim() && !to.trim())" @confirm="onConfirm">
          {{ t("series.deletePoints") }}
        </ConfirmButton>
      </div>
    </fieldset>
    <p v-if="message" class="error" role="alert">{{ message }}</p>
    <p v-if="deleted !== null" class="text-sm" role="status" data-test="deleted">{{ t("series.deleted", { n: deleted }) }}</p>
  </section>
</template>
