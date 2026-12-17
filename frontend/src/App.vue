<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { LOCALES, setLocale, type Locale } from "@/i18n";

const { t, locale } = useI18n();

function onLocale(event: Event) {
  setLocale((event.target as HTMLSelectElement).value as Locale);
}
</script>

<template>
  <div class="min-h-screen bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
    <header class="border-b border-slate-200 dark:border-slate-800">
      <div class="mx-auto flex max-w-5xl items-center justify-between px-4 py-3">
        <RouterLink to="/" class="font-semibold">{{ t("app.name") }}</RouterLink>
        <label class="flex items-center gap-2 text-sm">
          <span class="sr-only">{{ t("locale.label") }}</span>
          <select
            :value="locale"
            class="rounded border border-slate-300 bg-transparent px-2 py-1 dark:border-slate-700"
            @change="onLocale"
          >
            <option v-for="l in LOCALES" :key="l" :value="l">{{ l.toUpperCase() }}</option>
          </select>
        </label>
      </div>
    </header>
    <main class="mx-auto max-w-5xl px-4 py-8">
      <RouterView />
    </main>
  </div>
</template>
