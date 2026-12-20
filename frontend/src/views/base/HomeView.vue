<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useDirectoryStore } from "@/stores/directory";

const { t } = useI18n();
const directory = useDirectoryStore();
// Every space lives on its own subdomain of this host; there is nothing to log in to here.
const address = `<your-space>.${window.location.host}`;

// The directory is extra: without it the landing page still says where the spaces are.
onMounted(() => void directory.load().catch(() => undefined));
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
    <section v-if="directory.spaces.length" class="space-y-3" data-test="directory">
      <div>
        <h2 class="text-xl font-semibold">{{ t("home.directory") }}</h2>
        <p class="text-sm text-slate-500">{{ t("home.directoryHint") }}</p>
      </div>
      <ul class="divide-y divide-slate-200 dark:divide-slate-800">
        <li v-for="s in directory.spaces" :key="s.slug" class="space-y-1 py-3" :data-test="`public-${s.slug}`">
          <!-- Server-rendered public pages: a full page load, not an SPA route. -->
          <a :href="s.url" class="link font-medium">{{ s.name }}</a>
          <p v-if="s.description" class="text-sm text-slate-600 dark:text-slate-400">{{ s.description }}</p>
        </li>
      </ul>
    </section>
  </section>
</template>
