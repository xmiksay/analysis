<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { SpaceRef } from "@/api/types";
import ConfirmButton from "@/components/ConfirmButton.vue";
import { useAction } from "@/composables/useAction";
import { useFollowsStore } from "@/stores/follows";
import { useSharingStore } from "@/stores/sharing";

/** What this space may follow (grants offered to it, public spaces) and what it follows. */
const { t } = useI18n();
const store = useSharingStore();
const follows = useFollowsStore();
const followAct = useAction();
const unfollowAct = useAction();

type Available = { space: SpaceRef; description: string; offer: boolean };

/** Offers first; a public space that also granted read is listed once, as an offer. */
const available = computed<Available[]>(() => {
  const offered = new Set(store.offers.map((o) => o.publisher.slug));
  return [
    ...store.offers.map((o) => ({ space: o.publisher, description: o.description, offer: true })),
    ...store.directory
      .filter((d) => !d.followed && !offered.has(d.space.slug))
      .map((d) => ({ space: d.space, description: d.description, offer: false })),
  ];
});
</script>

<template>
  <section class="space-y-3" data-test="available">
    <h2 class="text-lg font-semibold">{{ t("sharing.available") }}</h2>
    <p class="text-sm text-slate-500">{{ t("sharing.availableHint") }}</p>
    <p v-if="followAct.message.value" class="error" role="alert" data-test="follow-error">{{ followAct.message.value }}</p>
    <ul v-if="available.length" class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="a in available" :key="a.space.slug" class="flex flex-wrap items-center gap-3 py-2" :data-test="`available-${a.space.slug}`">
        <span class="font-medium">{{ a.space.name }}</span>
        <code class="text-xs text-slate-500">{{ a.space.slug }}</code>
        <span class="text-xs text-slate-500">{{ a.offer ? t("sharing.offer") : t("sharing.public") }}</span>
        <span v-if="a.description" class="w-full text-slate-600 dark:text-slate-400">{{ a.description }}</span>
        <button
          type="button"
          class="btn ml-auto"
          :disabled="followAct.busy.value"
          data-test="follow"
          @click="followAct.run(() => store.follow(a.space.slug))"
        >
          {{ t("sharing.follow") }}
        </button>
      </li>
    </ul>
    <p v-else class="text-sm text-slate-500">{{ t("sharing.noAvailable") }}</p>
  </section>

  <section class="space-y-3" data-test="follows">
    <h2 class="text-lg font-semibold">{{ t("sharing.follows") }}</h2>
    <p v-if="unfollowAct.message.value" class="error" role="alert" data-test="unfollow-error">{{ unfollowAct.message.value }}</p>
    <ul v-if="follows.follows.length" class="divide-y divide-slate-200 text-sm dark:divide-slate-800">
      <li v-for="f in follows.follows" :key="f.publisher.slug" class="flex flex-wrap items-center gap-3 py-2" :data-test="`follow-${f.publisher.slug}`">
        <RouterLink :id="`follow-${f.publisher.slug}`" :to="`/@${f.publisher.slug}/`" class="link font-medium">{{ f.publisher.name }}</RouterLink>
        <code class="text-xs text-slate-500">{{ f.publisher.slug }}</code>
        <span class="text-xs text-slate-500">{{ t(`shared.via.${f.via}`) }}</span>
        <div class="ml-auto">
          <ConfirmButton
            :message="t('sharing.confirmUnfollow', { name: f.publisher.name })"
            :confirm-label="t('sharing.unfollow')"
            :disabled="unfollowAct.busy.value"
            :describedby="`follow-${f.publisher.slug}`"
            @confirm="unfollowAct.run(() => store.unfollow(f.publisher.slug))"
          >
            {{ t("sharing.unfollow") }}
          </ConfirmButton>
        </div>
      </li>
    </ul>
    <p v-else class="text-sm text-slate-500">{{ t("sharing.noFollows") }}</p>
  </section>
</template>
