<script setup lang="ts">
import { useI18n } from "vue-i18n";

const { t } = useI18n();
// Every space lives on its own subdomain of this host; there is nothing to log in to here.
const address = `<your-space>.${window.location.host}`;
</script>

<template>
  <section class="space-y-6">
    <div>
      <h1 class="text-3xl font-bold">{{ t("app.name") }}</h1>
      <p class="mt-2 text-slate-600 dark:text-slate-400">{{ t("app.tagline") }}</p>
    </div>
    <i18n-t keypath="home.openSpace" tag="p" data-test="open-space">
      <template #address>
        <code class="rounded bg-slate-100 px-1.5 py-0.5 dark:bg-slate-800">{{ address }}</code>
      </template>
    </i18n-t>
  </section>
</template>
