<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useAction } from "@/composables/useAction";
import { formatDate } from "@/format";
import { useSharingStore } from "@/stores/sharing";
import FollowSection from "./sharing/FollowSection.vue";
import GrantsSection from "./sharing/GrantsSection.vue";
import VisibilityForm from "./sharing/VisibilityForm.vue";

/** The owner's trust settings (docs/api/spaces.md → Trust). */
const { t, locale } = useI18n();
const store = useSharingStore();
const load = useAction();

onMounted(() => void load.run(store.load));
</script>

<template>
  <div class="space-y-8" data-test="sharing">
    <p class="text-sm text-slate-600 dark:text-slate-400">{{ t("sharing.intro") }}</p>
    <VisibilityForm />
    <p v-if="load.message.value" class="error" data-test="sharing-error">{{ load.message.value }}</p>
    <GrantsSection />
    <FollowSection />
    <section class="space-y-3" data-test="followers">
      <h2 class="text-lg font-semibold">{{ t("sharing.followers") }}</h2>
      <p class="text-sm text-slate-500">{{ t("sharing.followersHint") }}</p>
      <ul v-if="store.followers.length" class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
        <li v-for="f in store.followers" :key="f.reader.slug" class="flex flex-wrap items-center gap-3 py-2" :data-test="`follower-${f.reader.slug}`">
          <span class="font-medium">{{ f.reader.name }}</span>
          <code class="text-xs text-slate-500">{{ f.reader.slug }}</code>
          <span class="text-xs text-slate-500">{{ t(`shared.via.${f.via}`) }}</span>
          <span class="text-xs text-slate-500">{{ formatDate(f.created_at, locale) }}</span>
        </li>
      </ul>
      <p v-else class="text-sm text-slate-500">{{ t("sharing.noFollowers") }}</p>
    </section>
  </div>
</template>
