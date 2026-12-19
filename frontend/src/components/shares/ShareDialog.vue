<script setup lang="ts">
import { computed, nextTick, onMounted, ref, useId } from "vue";
import { useI18n } from "vue-i18n";
import type { ShareKind, ShareSaved } from "@/api/types";
import CopyButton from "@/components/CopyButton.vue";
import { useAction } from "@/composables/useAction";
import { DEFAULT_EXPIRY, expiryToSend, type ExpiryChoice } from "@/content/shares";
import { formatDate } from "@/format";
import { toSummary, useSharesStore } from "@/stores/shares";
import ExpiryPicker from "./ExpiryPicker.vue";
import ShareControls from "./ShareControls.vue";
import ShareExpiry from "./ShareExpiry.vue";
import ShareWarnings from "./ShareWarnings.vue";

/**
 * Sharing one record: a new public link (with an optional expiry) and the record's existing links. A modal
 * `<dialog>` where the browser has `showModal` (focus trap, Esc closes), else an open dialog.
 */
const props = defineProps<{ kind: ShareKind; shareKey: string; title: string }>();
const emit = defineEmits<{ close: [] }>();
const { t, locale } = useI18n();
const store = useSharesStore();
const load = useAction();
const create = useAction();
const id = useId();

const dialog = ref<HTMLDialogElement | null>(null);
const choice = ref<ExpiryChoice>(DEFAULT_EXPIRY);
const day = ref("");
/** The link just created (also listed below, with its actions) and what its snapshot left out. */
const created = ref<ShareSaved | null>(null);

const shares = computed(() =>
  store.record?.kind === props.kind && store.record.key === props.shareKey ? store.record.items : [],
);
/** Gone once revoked; shown from the create's answer when the record's list did not load. */
const createdRow = computed(() => {
  const c = created.value;
  if (!c) return null;
  return shares.value.find((s) => s.id === c.share.id) ?? (store.record ? null : toSummary(c.share));
});

async function onCreate() {
  await create.run(async () => {
    created.value = await store.create(props.kind, props.shareKey, expiryToSend(choice.value, day.value));
  });
}

function close() {
  if (dialog.value?.open && typeof dialog.value.close === "function") dialog.value.close();
  emit("close");
}

onMounted(async () => {
  await nextTick();
  const d = dialog.value;
  if (d && typeof d.showModal === "function") {
    if (!d.open) d.showModal();
  } else d?.setAttribute("open", "");
  void load.run(() => store.loadRecord(props.kind, props.shareKey));
});
</script>

<template>
  <dialog
    ref="dialog"
    :aria-labelledby="`${id}-title`"
    class="m-auto w-full max-w-2xl space-y-5 rounded bg-white p-6 text-slate-900 shadow backdrop:bg-black/40 dark:bg-slate-900 dark:text-slate-100"
    data-test="share-dialog"
    @cancel.prevent="close"
  >
    <div class="flex items-start gap-2">
      <h2 :id="`${id}-title`" class="flex-1 text-xl font-semibold break-words">{{ t("shares.dialogTitle", { title }) }}</h2>
      <button type="button" class="btn px-2 py-0" :aria-label="t('common.close')" data-test="share-close" @click="close">×</button>
    </div>
    <p class="text-sm text-slate-500">{{ t("shares.intro") }}</p>

    <section v-if="created && createdRow" class="space-y-2 rounded border border-green-300 p-3 dark:border-green-800" data-test="share-created">
      <h3 class="font-medium">{{ t("shares.created") }}</h3>
      <div class="flex flex-wrap items-center gap-2">
        <input :value="createdRow.url" readonly class="input min-w-0 flex-1 font-mono text-xs" :aria-label="t('shares.link')" data-test="share-url" @focus="($event.target as HTMLInputElement).select()" />
        <CopyButton :text="createdRow.url" data-test="copy-created" />
        <a :href="createdRow.url" target="_blank" rel="noopener noreferrer" class="link text-sm" data-test="open-created">
          {{ t("shares.open") }} <span aria-hidden="true">↗</span><span class="sr-only">{{ t("shares.newTab") }}</span>
        </a>
      </div>
      <p class="text-xs text-slate-500">{{ t("shares.expiry") }}: <ShareExpiry :share="createdRow" /></p>
      <ShareWarnings :warnings="created.warnings" />
    </section>

    <form class="space-y-3" data-test="share-form" @submit.prevent="onCreate">
      <h3 class="font-medium">{{ t("shares.newLink") }}</h3>
      <div class="flex flex-wrap items-end gap-3">
        <ExpiryPicker v-model="choice" v-model:day="day" :disabled="create.busy.value" />
        <button type="submit" class="btn-primary" :disabled="create.busy.value || (choice === 'custom' && !day)" data-test="share-create">
          {{ create.busy.value ? t("shares.creating") : t("shares.create") }}
        </button>
      </div>
      <p v-if="create.message.value" class="error" role="alert" data-test="create-error">{{ create.message.value }}</p>
    </form>

    <section class="space-y-2" data-test="record-shares">
      <h3 class="font-medium">{{ t("shares.existing") }}</h3>
      <p v-if="load.message.value" class="error" role="alert">{{ load.message.value }}</p>
      <p v-else-if="load.busy.value && !store.record" class="text-sm text-slate-500">{{ t("common.loading") }}</p>
      <p v-else-if="!shares.length" class="text-sm text-slate-500" data-test="no-shares">{{ t("shares.noneForRecord") }}</p>
      <ul v-else class="divide-y divide-slate-200 dark:divide-slate-800">
        <li v-for="s in shares" :key="s.id" class="space-y-2 py-3" :data-test="`record-share-${s.id}`">
          <a :href="s.url" target="_blank" rel="noopener noreferrer" class="link block font-mono text-xs break-all">
            {{ s.url }}<span class="sr-only">{{ t("shares.newTab") }}</span>
          </a>
          <div class="flex flex-wrap gap-x-3 text-xs text-slate-500">
            <span>{{ t("shares.createdBy", { who: s.created_by.label, at: formatDate(s.created_at, locale) }) }}</span>
            <span>{{ t("shares.snapshot", { at: formatDate(s.snapshot_at, locale) }) }}</span>
            <span>{{ t("shares.expiry") }}: <ShareExpiry :share="s" /></span>
            <span>{{ t("shares.lastUsed") }}: {{ s.last_used_at ? formatDate(s.last_used_at, locale) : t("shares.notUsed") }}</span>
          </div>
          <ShareControls :share="s" />
        </li>
      </ul>
    </section>

    <div class="text-right">
      <button type="button" class="btn" @click="close">{{ t("common.close") }}</button>
    </div>
  </dialog>
</template>
