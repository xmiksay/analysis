<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { CreatedFeedToken } from "@/api/types";
import SecretBox from "@/components/SecretBox.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";

const { t, locale } = useI18n();
const context = useContextStore();
const store = useSpaceStore();
const create = useAction();
const list = useAction();

const name = ref("");
/** Shown once: the server never returns the secret or its URLs again. */
const created = ref<CreatedFeedToken | null>(null);
/** An admin sees everyone's tokens: name whose each one is. */
const showMember = computed(() => context.can("admin"));

async function submit() {
  await create.run(async () => {
    created.value = await store.createFeedToken(name.value);
    name.value = "";
  });
}

function revoke(id: string, tokenName: string) {
  if (!window.confirm(t("feedTokens.confirmRevoke", { name: tokenName }))) return;
  void list.run(() => store.revokeFeedToken(id));
}

onMounted(() => void list.run(store.loadFeedTokens));
</script>

<template>
  <section class="space-y-6">
    <h1 class="text-2xl font-bold">{{ t("nav.feed-tokens") }}</h1>
    <p class="text-sm text-slate-600 dark:text-slate-400">{{ t("feedTokens.intro") }}</p>

    <form class="flex flex-wrap items-end gap-3" data-test="feed-token-form" @submit.prevent="submit">
      <label class="flex flex-col gap-1 text-sm">
        {{ t("tokens.name") }}
        <input v-model="name" required maxlength="100" class="input" />
      </label>
      <button type="submit" class="btn-primary" :disabled="create.busy.value">{{ t("feedTokens.create") }}</button>
    </form>
    <p v-if="create.message.value" class="error">{{ create.message.value }}</p>

    <div v-if="created" class="fixed inset-0 z-10 flex items-center justify-center bg-black/40 p-4" data-test="feed-secret-dialog">
      <div role="dialog" aria-modal="true" class="w-full max-w-2xl space-y-4 rounded bg-white p-6 shadow dark:bg-slate-900">
        <h2 class="text-xl font-semibold">{{ t("tokens.createdTitle") }}</h2>
        <p class="text-sm">{{ t("feedTokens.secretOnce") }}</p>
        <div class="space-y-1">
          <p class="text-sm font-medium">{{ t("feedTokens.atom") }}</p>
          <SecretBox data-test="atom-url" :value="created.urls.atom" />
        </div>
        <div class="space-y-1">
          <p class="text-sm font-medium">{{ t("feedTokens.widget") }}</p>
          <SecretBox data-test="widget-url" :value="created.urls.widget" />
        </div>
        <div class="space-y-1">
          <p class="text-sm font-medium">{{ t("feedTokens.secret") }}</p>
          <SecretBox data-test="feed-secret" :value="created.secret" />
        </div>
        <div class="text-right">
          <button type="button" data-test="close" class="btn-primary" @click="created = null">{{ t("common.done") }}</button>
        </div>
      </div>
    </div>

    <p v-if="list.message.value" class="error">{{ list.message.value }}</p>
    <p v-else-if="!store.feedTokens.length" class="text-sm text-slate-500">{{ t("feedTokens.none") }}</p>
    <table v-else class="w-full text-left text-sm">
      <thead class="text-slate-500">
        <tr>
          <th class="py-2">{{ t("tokens.name") }}</th>
          <th>{{ t("tokens.prefix") }}</th>
          <th v-if="showMember">{{ t("feedTokens.member") }}</th>
          <th>{{ t("tokens.lastUsed") }}</th>
          <th></th>
        </tr>
      </thead>
      <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
        <tr v-for="tok in store.feedTokens" :key="tok.id" data-test="feed-token">
          <td class="py-2">{{ tok.name }}</td>
          <td><code>af_{{ tok.prefix }}_…</code></td>
          <td v-if="showMember" data-test="feed-token-member">
            <template v-if="tok.mine">{{ t("feedTokens.you") }}</template>
            <template v-else>{{ tok.member?.name ?? tok.member?.email ?? "—" }}</template>
          </td>
          <td>{{ tok.last_used_at ? formatDate(tok.last_used_at, locale) : t("tokens.never") }}</td>
          <td class="text-right">
            <button type="button" class="btn-danger" :disabled="list.busy.value" @click="revoke(tok.id, tok.name)">
              {{ t("common.revoke") }}
            </button>
          </td>
        </tr>
      </tbody>
    </table>
  </section>
</template>
