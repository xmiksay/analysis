<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { useContextStore } from "@/stores/context";

const { t } = useI18n();
const context = useContextStore();
</script>

<template>
  <section class="space-y-4" data-test="no-access">
    <h1 class="text-2xl font-bold">{{ t("noAccess.title") }}</h1>
    <p class="text-slate-600 dark:text-slate-400">{{ t("noAccess.body") }}</p>
    <a v-if="!context.user" :href="context.loginUrl()" class="btn-primary inline-block">{{ t("auth.login") }}</a>
    <a :href="context.baseUrl" class="link block">{{ t("nav.mySpaces") }}</a>
  </section>
</template>
