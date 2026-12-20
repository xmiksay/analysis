<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { useRoute } from "vue-router";
import { useFollowsStore } from "@/stores/follows";

/** The sidebar's list of followed spaces, each opening its reader views (`/@{space}/`); hidden while there is none. */
const { t } = useI18n();
const route = useRoute();
const store = useFollowsStore();

/** The route is in that space's reader views (RouterLink's own `aria-current` marks only the exact link). */
const current = (slug: string) => typeof route.params.space === "string" && route.params.space.toLowerCase() === slug;

// Secondary to the page: a failure leaves the list empty.
onMounted(() => void store.load().catch(() => undefined));
</script>

<template>
  <nav v-if="store.follows.length" :aria-label="t('shared.followed')" class="space-y-2 text-sm" data-test="followed-spaces">
    <h2 class="text-xs font-semibold tracking-wide text-slate-500 uppercase">{{ t("shared.followed") }}</h2>
    <ul class="space-y-1">
      <li v-for="f in store.follows" :key="f.publisher.slug">
        <RouterLink
          :to="`/@${f.publisher.slug}/`"
          class="hover:underline"
          :class="{ 'font-semibold': current(f.publisher.slug) }"
          :aria-current="current(f.publisher.slug) ? 'page' : undefined"
          :title="f.description || undefined"
        >
          {{ f.publisher.name }}
        </RouterLink>
      </li>
    </ul>
  </nav>
</template>
