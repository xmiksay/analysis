<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import ConfirmButton from "@/components/ConfirmButton.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useSharingStore } from "@/stores/sharing";

/** The read grants this space gave: add by the reader's slug, revoke (which ends the reader's follow). */
const { t, locale } = useI18n();
const store = useSharingStore();
const add = useAction();
const revoke = useAction();

const reader = ref("");
const granted = ref("");

async function submit() {
  const slug = reader.value.trim().toLowerCase();
  granted.value = "";
  if (slug && (await add.run(() => store.grant(slug)))) {
    granted.value = slug;
    reader.value = "";
  }
}
</script>

<template>
  <section class="space-y-3" data-test="grants">
    <h2 class="text-lg font-semibold">{{ t("sharing.grants") }}</h2>
    <p class="text-sm text-slate-500">{{ t("sharing.grantsHint") }}</p>
    <form class="flex flex-wrap items-end gap-2" data-test="grant-form" @submit.prevent="submit">
      <label class="flex flex-col gap-1 text-sm">
        {{ t("sharing.reader") }}
        <input v-model="reader" required class="input" autocomplete="off" data-test="grant-reader" @input="granted = ''" />
      </label>
      <button type="submit" class="btn-primary" :disabled="add.busy.value">{{ t("sharing.grant") }}</button>
    </form>
    <p v-if="add.message.value" class="error" data-test="grant-error" role="alert">{{ add.message.value }}</p>
    <p v-else-if="granted" class="text-sm text-emerald-700 dark:text-emerald-400">{{ t("sharing.granted", { slug: granted }) }}</p>
    <p v-if="revoke.message.value" class="error" role="alert">{{ revoke.message.value }}</p>
    <ul v-if="store.grants.length" class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="g in store.grants" :key="g.reader" class="flex flex-wrap items-center gap-3 py-2" :data-test="`grant-${g.reader}`">
        <!-- The reader's name only once it follows (a grant must not disclose a private space's name). -->
        <span v-if="g.name" :id="`grant-${g.reader}`" class="font-medium">{{ g.name }}</span>
        <code :id="g.name ? undefined : `grant-${g.reader}`" class="text-xs text-slate-500">{{ g.reader }}</code>
        <span class="text-xs" :class="g.followed ? 'text-emerald-700 dark:text-emerald-400' : 'text-slate-500'">
          {{ g.followed ? t("sharing.followsYou") : t("sharing.pending") }}
        </span>
        <span class="text-xs text-slate-500">{{ formatDate(g.created_at, locale) }}</span>
        <div class="ml-auto">
          <ConfirmButton
            :message="t('sharing.confirmRevoke', { name: g.name ?? g.reader })"
            :confirm-label="t('common.revoke')"
            :disabled="revoke.busy.value"
            :describedby="`grant-${g.reader}`"
            @confirm="revoke.run(() => store.revoke(g.reader))"
          >
            {{ t("common.revoke") }}
          </ConfirmButton>
        </div>
      </li>
    </ul>
    <p v-else class="text-sm text-slate-500">{{ t("sharing.noGrants") }}</p>
  </section>
</template>
