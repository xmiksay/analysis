<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { ShareSummary, ShareWarning } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import CopyButton from "@/components/CopyButton.vue";
import { useAction } from "@/composables/useAction";
import { DEFAULT_EXPIRY, expiryOf, type ExpiryChoice } from "@/content/shares";
import { useSharesStore } from "@/stores/shares";
import ExpiryPicker from "./ExpiryPicker.vue";
import ShareWarnings from "./ShareWarnings.vue";

/** One share's actions: copy the link, refresh the snapshot, change the expiry, revoke. Any member may. */
const props = defineProps<{ share: ShareSummary }>();
const { t } = useI18n();
const store = useSharesStore();
const act = useAction();

const editing = ref(false);
const choice = ref<ExpiryChoice>(DEFAULT_EXPIRY);
const day = ref("");
const expiry = computed(() => expiryOf(choice.value, day.value));
/** What the last refresh left out. */
const warnings = ref<ShareWarning[]>([]);
const refreshed = ref(false);

function startEdit() {
  choice.value = DEFAULT_EXPIRY;
  day.value = "";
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
  // Counted from the click, not from when the form opened (the computed caches its `now`).
  const at = expiryOf(choice.value, day.value);
  if (at === undefined) return;
  if (await act.run(() => store.setExpiry(props.share.id, at))) editing.value = false;
}
</script>

<template>
  <div class="space-y-2" :data-test="`share-controls-${share.id}`">
    <div class="flex flex-wrap gap-2">
      <CopyButton :text="share.url" data-test="copy-link" />
      <ConfirmButton
        :message="t('shares.confirmRefresh', { title: share.title })"
        :confirm-label="t('shares.refresh')"
        :danger="false"
        :disabled="act.busy.value"
        data-test="refresh"
        @confirm="onRefresh"
      >
        {{ t("shares.refresh") }}
      </ConfirmButton>
      <button type="button" class="btn" :aria-expanded="editing" :disabled="act.busy.value" data-test="change-expiry" @click="editing ? (editing = false) : startEdit()">
        {{ t("shares.changeExpiry") }}
      </button>
      <ConfirmButton
        :message="t('shares.confirmRevoke', { title: share.title })"
        :confirm-label="t('common.revoke')"
        :disabled="act.busy.value"
        data-test="revoke"
        @confirm="act.run(() => store.revoke(share.id))"
      >
        {{ t("common.revoke") }}
      </ConfirmButton>
    </div>
    <form v-if="editing" class="flex flex-wrap items-end gap-2" data-test="expiry-form" @submit.prevent="onSaveExpiry">
      <ExpiryPicker v-model="choice" v-model:day="day" :disabled="act.busy.value" />
      <button type="submit" class="btn-primary" :disabled="act.busy.value || expiry === undefined">{{ t("common.save") }}</button>
      <button type="button" class="btn" @click="editing = false">{{ t("common.cancel") }}</button>
    </form>
    <p v-if="act.message.value" class="error" role="alert" data-test="share-error">{{ act.message.value }}</p>
    <p v-if="refreshed" class="text-sm text-green-700 dark:text-green-300" role="status" data-test="refreshed">{{ t("shares.refreshed") }}</p>
    <ShareWarnings :warnings="warnings" />
  </div>
</template>
