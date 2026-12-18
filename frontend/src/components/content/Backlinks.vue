<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { Backlink } from "@/api/types";
import { recordPath } from "@/content/links";

defineProps<{ backlinks: readonly Backlink[]; total: number }>();
const { t } = useI18n();
</script>

<template>
  <section v-if="total > 0" class="space-y-2" data-test="backlinks">
    <h2 class="text-lg font-semibold">{{ t("content.backlinks", { n: total }) }}</h2>
    <ul class="space-y-1 text-sm">
      <li v-for="b in backlinks" :key="`${b.kind}:${b.key}`" class="flex items-baseline gap-2">
        <span class="w-24 shrink-0 text-xs text-slate-500">{{ t(`linkKind.${b.kind}`) }}</span>
        <RouterLink :to="recordPath(b.kind, b.key)" class="link">{{ b.title }}</RouterLink>
      </li>
    </ul>
    <p v-if="total > backlinks.length" class="text-xs text-slate-500">
      {{ t("content.moreBacklinks", { n: total - backlinks.length }) }}
    </p>
  </section>
</template>
