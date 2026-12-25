<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import Badge from "@/components/content/Badge.vue";
import ShareControls from "@/components/shares/ShareControls.vue";
import ShareExpiry from "@/components/shares/ShareExpiry.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useSharesStore } from "@/stores/shares";

/** The space's public links, newest first (expired ones until the cleanup); any member manages them. */
const { t, locale } = useI18n();
const store = useSharesStore();
const load = useAction();
const more = useAction();

onMounted(() => void load.run(() => store.load({})));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.shares") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.total }) }}</span>
    </header>
    <p class="text-sm text-slate-500">{{ t("shares.pageIntro") }}</p>
    <p v-if="load.message.value" class="error" data-test="error">{{ load.message.value }}</p>
    <p v-else-if="load.busy.value && !store.items.length" class="text-slate-500" data-test="loading">{{ t("common.loading") }}</p>
    <p v-else-if="!store.items.length" class="text-slate-500" data-test="none">{{ t("shares.none") }}</p>
    <div v-else class="relative overflow-x-auto">
      <table class="w-full text-left text-sm" data-test="share-table">
        <thead class="text-slate-500">
          <tr>
            <th scope="col" class="py-2 pr-3">{{ t("shares.title") }}</th>
            <th scope="col" class="pr-3">{{ t("shares.createdAt") }}</th>
            <th scope="col" class="pr-3">{{ t("shares.expiry") }}</th>
            <th scope="col" class="pr-3">{{ t("shares.lastUsed") }}</th>
            <th scope="col"><span class="sr-only">{{ t("shares.actions") }}</span></th>
          </tr>
        </thead>
        <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
          <tr v-for="s in store.items" :key="s.id" class="align-top" :data-test="`share-${s.id}`">
            <td class="space-y-1 py-2 pr-3">
              <RouterLink :to="s.origin_path" class="font-medium hover:underline" data-test="origin">{{ s.title }}</RouterLink>
              <div class="flex flex-wrap items-center gap-2 text-xs text-slate-500">
                <Badge data-test="kind">{{ t(`shares.kind.${s.kind}`) }}</Badge>
                <a :href="s.url" target="_blank" rel="noopener noreferrer" class="link break-all" data-test="url">
                  {{ s.url }}<span class="sr-only">{{ t("shares.newTab") }}</span>
                </a>
              </div>
            </td>
            <td class="py-2 pr-3">
              {{ formatDate(s.created_at, locale) }}
              <span class="block text-xs text-slate-500">{{ s.created_by.label }}</span>
            </td>
            <td class="py-2 pr-3"><ShareExpiry :share="s" /></td>
            <td class="py-2 pr-3" data-test="last-used">{{ s.last_used_at ? formatDate(s.last_used_at, locale) : t("shares.notUsed") }}</td>
            <td class="py-2"><ShareControls :share="s" /></td>
          </tr>
        </tbody>
      </table>
    </div>
    <p v-if="more.message.value" class="error">{{ more.message.value }}</p>
    <button v-if="store.hasMore" type="button" class="btn" data-test="more" :disabled="more.busy.value || load.busy.value" @click="more.run(store.more)">
      {{ t("common.loadMore") }}
    </button>
  </section>
</template>
