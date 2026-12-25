<script setup lang="ts">
import { computed } from "vue";
import { useContextStore } from "@/stores/context";

/**
 * The deployed build on every page: `v{version} · {commit} · {date}`, the commit (short) linking to it on GitHub.
 * A local build reads `dev` for the commit and the date (no link); nothing before the context is loaded.
 */
const REPO = "https://github.com/xmiksay/analysis";
const context = useContextStore();
const build = computed(() => context.ctx?.build ?? null);
/** Only a real SHA links, never `dev`. */
const sha = computed(() => (build.value && /^[0-9a-f]{7,40}$/i.test(build.value.commit) ? build.value.commit : null));
</script>

<template>
  <footer v-if="build" class="border-t border-slate-200 dark:border-slate-800" data-test="footer">
    <p class="mx-auto max-w-7xl px-4 py-3 text-xs text-slate-500 tabular-nums" data-test="build">
      <span data-test="build-version">v{{ build.version }}</span> ·
      <a v-if="sha" :href="`${REPO}/commit/${sha}`" class="hover:underline" target="_blank" rel="noopener noreferrer" data-test="commit">{{ sha.slice(0, 7) }}</a>
      <span v-else data-test="commit">{{ build.commit }}</span> · <span data-test="built-at">{{ build.built_at }}</span>
    </p>
  </footer>
</template>
