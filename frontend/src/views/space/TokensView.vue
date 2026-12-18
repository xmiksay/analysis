<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Role } from "@/api/types";
import McpConnect from "@/components/McpConnect.vue";
import RoleSelect from "@/components/RoleSelect.vue";
import TokenSecretDialog from "@/components/TokenSecretDialog.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { lower, rolesUpTo } from "@/roles";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";

const { t, locale } = useI18n();
const context = useContextStore();
const store = useSpaceStore();
const create = useAction();
const list = useAction();

const name = ref("");
const role = ref<Role>("viewer");
/** A token never gets `owner`, nor more than its creator. */
const roles = computed(() => (context.role ? rolesUpTo(lower(context.role, "admin")) : []));
/** Shown once: the server never returns it again. */
const secret = ref("");

async function submit() {
  await create.run(async () => {
    secret.value = await store.createToken(name.value, role.value);
    name.value = "";
  });
}

function revoke(id: string, tokenName: string) {
  if (!window.confirm(t("tokens.confirmRevoke", { name: tokenName }))) return;
  void list.run(() => store.revokeToken(id));
}

onMounted(() => void list.run(store.loadTokens));
</script>

<template>
  <section class="space-y-6">
    <h1 class="text-2xl font-bold">{{ t("nav.tokens") }}</h1>

    <form class="flex flex-wrap items-end gap-3" data-test="token-form" @submit.prevent="submit">
      <label class="flex flex-col gap-1 text-sm">
        {{ t("tokens.name") }}
        <input v-model="name" required class="input" />
      </label>
      <label class="flex flex-col gap-1 text-sm">
        {{ t("members.role") }}
        <RoleSelect v-model="role" :roles="roles" />
      </label>
      <button type="submit" class="btn-primary" :disabled="create.busy.value">{{ t("tokens.create") }}</button>
    </form>
    <p v-if="create.message.value" class="error">{{ create.message.value }}</p>

    <McpConnect class="rounded border border-slate-200 p-4 dark:border-slate-800" />

    <TokenSecretDialog v-if="secret" :secret="secret" @close="secret = ''" />

    <p v-if="list.message.value" class="error">{{ list.message.value }}</p>
    <p v-else-if="!store.tokens.length" class="text-sm text-slate-500">{{ t("tokens.none") }}</p>
    <table v-else class="w-full text-left text-sm">
      <thead class="text-slate-500">
        <tr>
          <th class="py-2">{{ t("tokens.name") }}</th>
          <th>{{ t("tokens.prefix") }}</th>
          <th>{{ t("members.role") }}</th>
          <th>{{ t("tokens.createdBy") }}</th>
          <th>{{ t("tokens.lastUsed") }}</th>
          <th></th>
        </tr>
      </thead>
      <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
        <tr v-for="tok in store.tokens" :key="tok.id" data-test="token">
          <td class="py-2">{{ tok.name }}</td>
          <td><code>an_{{ tok.prefix }}_…</code></td>
          <td>{{ t(`roles.${tok.role}`) }}</td>
          <td data-test="token-creator">
            <template v-if="tok.created_by">
              {{ tok.created_by.name ?? tok.created_by.email }}
              <span v-if="tok.created_by.last_login_at" class="block text-xs text-slate-500">
                {{ t("tokens.lastLogin", { at: formatDate(tok.created_by.last_login_at, locale) }) }}
              </span>
            </template>
            <span v-else class="text-slate-500">{{ t("tokens.creatorGone") }}</span>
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
