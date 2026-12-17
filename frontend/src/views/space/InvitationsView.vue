<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Role } from "@/api/types";
import RoleSelect from "@/components/RoleSelect.vue";
import SecretBox from "@/components/SecretBox.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { rolesUpTo } from "@/roles";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";

const { t, locale } = useI18n();
const context = useContextStore();
const store = useSpaceStore();
const create = useAction();
const list = useAction();

const email = ref("");
const role = ref<Role>("viewer");
/** The accept link: the server returns it only in the create response. */
const link = ref("");

async function submit() {
  await create.run(async () => {
    link.value = await store.invite(email.value, role.value);
    email.value = "";
  });
}

onMounted(() => void list.run(store.loadInvitations));
</script>

<template>
  <section class="space-y-6">
    <h1 class="text-2xl font-bold">{{ t("nav.invitations") }}</h1>

    <p v-if="context.managedByIdp" data-test="idp-note" class="text-sm text-slate-500">{{ t("idp.managed") }}</p>
    <form v-else class="flex flex-wrap items-end gap-3" data-test="invite-form" @submit.prevent="submit">
      <label class="flex flex-col gap-1 text-sm">
        {{ t("invitations.email") }}
        <input v-model="email" type="email" required class="input" />
      </label>
      <label class="flex flex-col gap-1 text-sm">
        {{ t("members.role") }}
        <RoleSelect v-model="role" :roles="context.role ? rolesUpTo(context.role) : []" />
      </label>
      <button type="submit" class="btn-primary" :disabled="create.busy.value">{{ t("invitations.create") }}</button>
    </form>
    <p v-if="create.message.value" class="error">{{ create.message.value }}</p>

    <div v-if="link" class="space-y-1" data-test="invite-link">
      <p class="text-sm">{{ t("invitations.linkOnce") }}</p>
      <SecretBox :value="link" />
    </div>

    <div class="space-y-2">
      <h2 class="text-xl font-semibold">{{ t("invitations.pending") }}</h2>
      <p v-if="list.message.value" class="error">{{ list.message.value }}</p>
      <p v-else-if="!store.invitations.length" class="text-sm text-slate-500">{{ t("invitations.none") }}</p>
      <ul class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
        <li v-for="i in store.invitations" :key="i.id" class="flex items-center gap-4 py-2">
          <span class="flex-1">{{ i.email }}</span>
          <span>{{ t(`roles.${i.role}`) }}</span>
          <span class="text-slate-500">{{ t("invitations.expires", { at: formatDate(i.expires_at, locale) }) }}</span>
          <button
            type="button"
            class="btn-danger"
            :disabled="list.busy.value"
            @click="list.run(() => store.revokeInvitation(i.id))"
          >
            {{ t("common.revoke") }}
          </button>
        </li>
      </ul>
    </div>
  </section>
</template>
