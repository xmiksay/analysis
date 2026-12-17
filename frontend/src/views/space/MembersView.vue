<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { MemberInfo, Role } from "@/api/types";
import RoleSelect from "@/components/RoleSelect.vue";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { goTo } from "@/navigate";
import { rolesUpTo } from "@/roles";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";

const { t, locale } = useI18n();
const context = useContextStore();
const store = useSpaceStore();
const { busy, message, run } = useAction();

const isSelf = (m: MemberInfo) => m.user_id === context.user?.id;

/** Admins manage others; only owners touch owners; nobody when the IdP owns the roles (the server enforces the same). */
function manageable(m: MemberInfo): boolean {
  if (context.managedByIdp || !context.can("admin") || isSelf(m)) return false;
  return m.role !== "owner" || context.role === "owner";
}

const assignable = () => (context.role ? rolesUpTo(context.role) : []);

function setRole(m: MemberInfo, role: Role) {
  void run(() => store.setRole(m.user_id, role));
}

function remove(m: MemberInfo) {
  if (!window.confirm(t("members.confirmRemove", { who: m.email ?? m.name ?? m.user_id }))) return;
  void run(() => store.removeMember(m.user_id));
}

async function leave(m: MemberInfo) {
  if (!window.confirm(t("members.confirmLeave"))) return;
  if (await run(() => store.removeMember(m.user_id))) goTo("/");
}

onMounted(() => void run(store.loadMembers));
</script>

<template>
  <section class="space-y-4">
    <h1 class="text-2xl font-bold">{{ t("nav.members") }}</h1>
    <p v-if="context.managedByIdp" data-test="idp-note" class="text-sm text-slate-500">{{ t("idp.managed") }}</p>
    <p v-if="message" data-test="error" class="error">{{ message }}</p>
    <table class="w-full text-left text-sm">
      <thead class="text-slate-500">
        <tr>
          <th class="py-2">{{ t("members.member") }}</th>
          <th>{{ t("members.role") }}</th>
          <th>{{ t("members.joined") }}</th>
          <th></th>
        </tr>
      </thead>
      <tbody class="divide-y divide-slate-200 dark:divide-slate-800">
        <tr v-for="m in store.members" :key="m.user_id" :data-test="`member-${m.user_id}`">
          <td class="py-2">
            <div>{{ m.name ?? m.email }}</div>
            <div v-if="m.name && m.email" class="text-slate-500">{{ m.email }}</div>
            <span
              v-if="m.email && !m.email_verified"
              data-test="unverified"
              class="rounded bg-amber-100 px-1.5 text-xs text-amber-800 dark:bg-amber-900 dark:text-amber-200"
              :title="t('members.unverifiedHint')"
            >
              {{ t("members.unverified") }}
            </span>
          </td>
          <td>
            <RoleSelect
              v-if="manageable(m)"
              :model-value="m.role"
              :roles="assignable()"
              :disabled="busy"
              @update:model-value="setRole(m, $event)"
            />
            <span v-else data-test="role">{{ t(`roles.${m.role}`) }}</span>
          </td>
          <td>{{ formatDate(m.joined_at, locale) }}</td>
          <td class="text-right">
            <button v-if="isSelf(m) && !context.managedByIdp" type="button" data-test="leave" class="btn-danger" :disabled="busy" @click="leave(m)">
              {{ t("members.leave") }}
            </button>
            <button
              v-else-if="manageable(m)"
              type="button"
              data-test="remove"
              class="btn-danger"
              :disabled="busy"
              @click="remove(m)"
            >
              {{ t("members.remove") }}
            </button>
          </td>
        </tr>
      </tbody>
    </table>
  </section>
</template>
