<script setup lang="ts">
import { onMounted } from "vue";
import { useRoute } from "vue-router";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { useContextStore } from "@/stores/context";
import { useSpacesStore } from "@/stores/spaces";

const { t } = useI18n();
const route = useRoute();
const context = useContextStore();
const spaces = useSpacesStore();
const { busy, message, run } = useAction();

// Where the backend sends a login that went wrong.
const loginFailed = route.query.login === "failed";

onMounted(() => {
  if (context.user) void run(spaces.loadMine);
});
</script>

<template>
  <section class="space-y-6">
    <div>
      <h1 class="text-3xl font-bold">{{ t("app.name") }}</h1>
      <p class="mt-2 text-slate-600 dark:text-slate-400">{{ t("app.tagline") }}</p>
    </div>

    <div v-if="!context.user" class="space-y-3">
      <p v-if="loginFailed" data-test="login-failed" class="error">{{ t("auth.loginFailed") }}</p>
      <a data-test="login" :href="context.loginUrl(context.baseUrl + '/')" class="btn-primary inline-block">
        {{ t("auth.login") }}
      </a>
    </div>

    <div v-else class="space-y-3">
      <h2 class="text-xl font-semibold">{{ t("home.mySpaces") }}</h2>
      <p v-if="message" class="error">{{ message }}</p>
      <p v-else-if="!busy && !spaces.mine.length" data-test="no-spaces" class="text-slate-500">
        {{ t("home.noSpaces") }}
      </p>
      <ul class="divide-y divide-slate-200 dark:divide-slate-800" data-test="spaces">
        <li v-for="s in spaces.mine" :key="s.slug" class="flex items-center justify-between py-2">
          <a :href="s.url" class="link">{{ s.name }}</a>
          <span class="text-sm text-slate-500">{{ t(`roles.${s.role}`) }}</span>
        </li>
      </ul>
    </div>
  </section>
</template>
