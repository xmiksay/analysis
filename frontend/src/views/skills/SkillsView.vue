<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useContextStore } from "@/stores/context";
import { useSkillsStore } from "@/stores/skills";

/** The procedures the agent loads; editors write them. */
const { t, locale } = useI18n();
const store = useSkillsStore();
const context = useContextStore();
const load = useAction();

onMounted(() => void load.run(store.load));
</script>

<template>
  <section class="space-y-6">
    <header class="flex flex-wrap items-baseline gap-3">
      <h1 class="text-2xl font-bold">{{ t("nav.skills") }}</h1>
      <span class="text-sm text-slate-500" data-test="total">{{ t("common.total", { n: store.items.length }) }}</span>
      <RouterLink v-if="context.can('editor')" to="/new/skill" class="btn ml-auto" data-test="new-skill">{{ t("skills.new") }}</RouterLink>
    </header>
    <p class="text-sm text-slate-500">{{ t("skills.intro") }}</p>
    <p v-if="load.message.value" class="error" data-test="error">{{ load.message.value }}</p>
    <ul v-else-if="store.items.length" class="divide-y divide-slate-200 dark:divide-slate-800" data-test="skill-list">
      <li v-for="s in store.items" :key="s.slug" class="space-y-1 py-3" :data-test="`skill-${s.slug}`">
        <div class="flex flex-wrap items-baseline gap-2">
          <RouterLink :to="`/skills/${s.slug}`" class="font-medium hover:underline">{{ s.name }}</RouterLink>
          <code class="text-xs text-slate-500">{{ s.slug }}</code>
          <span class="text-xs text-slate-500">{{ formatDate(s.updated_at, locale) }}</span>
        </div>
        <p class="text-sm text-slate-600 dark:text-slate-400">{{ s.description }}</p>
      </li>
    </ul>
    <p v-else-if="!load.busy.value" class="text-slate-500">{{ t("skills.none") }}</p>
  </section>
</template>
