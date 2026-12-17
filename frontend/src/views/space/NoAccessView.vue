<script setup lang="ts">
import { useRoute } from "vue-router";
import { useI18n } from "vue-i18n";
import { useContextStore } from "@/stores/context";

const { t } = useI18n();
const route = useRoute();
const context = useContextStore();

// Where the backend sends a login that went wrong.
const loginFailed = route.query.login === "failed";
</script>

<template>
  <section class="space-y-4" data-test="no-access">
    <h1 class="text-2xl font-bold">{{ t("noAccess.title") }}</h1>
    <template v-if="context.user">
      <p data-test="no-access-member" class="text-slate-600 dark:text-slate-400">
        {{ t("noAccess.signedIn", { email: context.user.email ?? context.user.name ?? context.user.id }) }}
      </p>
    </template>
    <template v-else>
      <p v-if="loginFailed" data-test="login-failed" class="error">{{ t("auth.loginFailed") }}</p>
      <p class="text-slate-600 dark:text-slate-400">{{ t("noAccess.loggedOut") }}</p>
      <a data-test="login" :href="context.loginUrl(route.fullPath)" class="btn-primary inline-block">
        {{ t("auth.login") }}
      </a>
    </template>
  </section>
</template>
