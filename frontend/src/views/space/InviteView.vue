<script setup lang="ts">
import { ref } from "vue";
import { useRoute } from "vue-router";
import { useI18n } from "vue-i18n";
import type { Accepted } from "@/api/types";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useSpaceStore } from "@/stores/space";

const props = defineProps<{ token: string }>();
const { t } = useI18n();
const route = useRoute();
const context = useContextStore();
const store = useSpaceStore();
const { busy, error, message, run } = useAction();
const accepted = ref<Accepted | null>(null);

async function accept() {
  await run(async () => {
    accepted.value = await store.accept(props.token);
  });
}
</script>

<template>
  <section class="space-y-4">
    <h1 class="text-2xl font-bold">{{ t("invite.title") }}</h1>

    <div v-if="accepted" data-test="accepted" class="space-y-2">
      <p>{{ t("invite.joined", { space: accepted.space.name, role: t(`roles.${accepted.role}`) }) }}</p>
      <RouterLink to="/" class="link">{{ t("invite.open", { space: accepted.space.name }) }}</RouterLink>
    </div>

    <div v-else-if="!context.user" class="space-y-3">
      <p>{{ t("invite.loginFirst") }}</p>
      <a data-test="login" :href="context.loginUrl(route.fullPath)" class="btn-primary inline-block">
        {{ t("auth.login") }}
      </a>
    </div>

    <div v-else class="space-y-3">
      <p>{{ t("invite.prompt") }}</p>
      <p data-test="signed-in-as" class="text-slate-500">
        {{ t("invite.signedInAs", { email: context.user.email ?? context.user.name ?? context.user.id }) }}
      </p>
      <button type="button" data-test="accept" class="btn-primary" :disabled="busy" @click="accept">
        {{ t("invite.accept") }}
      </button>
      <p v-if="error" data-test="error" class="error">
        {{ error.status === 404 ? t("invite.invalid") : message }}
      </p>
    </div>
  </section>
</template>
