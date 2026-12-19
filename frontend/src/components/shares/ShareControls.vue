<script setup lang="ts">
import { ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import type { ShareSummary, ShareWarning } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import CopyButton from "@/components/CopyButton.vue";
import { useAction } from "@/composables/useAction";
import { choiceOf, expiryToSend, type ExpiryChoice } from "@/content/shares";
import { formatDate } from "@/format";
import { useSharesStore } from "@/stores/shares";
import ExpiryPicker from "./ExpiryPicker.vue";
import ShareWarnings from "./ShareWarnings.vue";

/** One share's actions: copy the link, refresh the snapshot, change the expiry, revoke. Any member may. */
const props = defineProps<{ share: ShareSummary }>();
const { t, locale } = useI18n();
const store = useSharesStore();
const act = useAction();
/** Names the share for the repeated row buttons (a record's links share one title: its creation tells them apart). */
const described = useId();

const editing = ref(false);
const choice = ref<ExpiryChoice>("never");
const day = ref("");
/** What the last refresh left out. */
const warnings = ref<ShareWarning[]>([]);
const refreshed = ref(false);

/** Starts from the share's current expiry. */
function startEdit() {
  ({ choice: choice.value, day: day.value } = choiceOf(props.share.expires_at ?? null));
  editing.value = true;
}

async function onRefresh() {
  refreshed.value = false;
  warnings.value = [];
  await act.run(async () => {
    warnings.value = (await store.refresh(props.share.id)).warnings;
    refreshed.value = true;
  });
}

async function onSaveExpiry() {
  if (await act.run(() => store.setExpiry(props.share.id, expiryToSend(choice.value, day.value)))) editing.value = false;
}
</script>

<template>
  <div class="space-y-2" :data-test="`share-controls-${share.id}`">
    <span :id="described" class="sr-only">{{ t("shares.rowLabel", { title: share.title, at: formatDate(share.created_at, locale) }) }}</span>
    <div class="flex flex-wrap gap-2">
      <CopyButton :text="share.url" :aria-describedby="described" data-test="copy-link" />
      <ConfirmButton
        :message="t('shares.confirmRefresh', { title: share.title })"
        :confirm-label="t('shares.refresh')"
        :danger="false"
        :disabled="act.busy.value"
        :describedby="described"
        data-test="refresh"
        @confirm="onRefresh"
      >
        {{ t("shares.refresh") }}
      </ConfirmButton>
      <button
        type="button"
        class="btn"
        :aria-expanded="editing"
        :aria-describedby="described"
        :disabled="act.busy.value"
        data-test="change-expiry"
        @click="editing ? (editing = false) : startEdit()"
      >
        {{ t("shares.changeExpiry") }}
      </button>
      <ConfirmButton
        :message="t('shares.confirmRevoke', { title: share.title })"
        :confirm-label="t('common.revoke')"
        :disabled="act.busy.value"
        :describedby="described"
        data-test="revoke"
        @confirm="act.run(() => store.revoke(share.id))"
      >
        {{ t("common.revoke") }}
      </ConfirmButton>
    </div>
    <form v-if="editing" class="flex flex-wrap items-end gap-2" data-test="expiry-form" @submit.prevent="onSaveExpiry">
      <ExpiryPicker v-model="choice" v-model:day="day" :disabled="act.busy.value" />
      <button type="submit" class="btn-primary" :aria-describedby="described" :disabled="act.busy.value || (choice === 'custom' && !day)" data-test="expiry-save">
        {{ t("common.save") }}
      </button>
      <button type="button" class="btn" @click="editing = false">{{ t("common.cancel") }}</button>
    </form>
    <p v-if="act.message.value" class="error" role="alert" data-test="share-error">{{ act.message.value }}</p>
    <p v-if="refreshed" class="text-sm text-green-700 dark:text-green-300" role="status" data-test="refreshed">{{ t("shares.refreshed") }}</p>
    <ShareWarnings :warnings="warnings" />
  </div>
</template>
