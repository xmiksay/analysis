import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get } from "@/api/client";
import type { FollowView } from "@/api/types";

/** The spaces this one follows (any member: the navigation, the search's space filter, reader labels). */
export const useFollowsStore = defineStore("follows", () => {
  const follows = ref<FollowView[]>([]);
  let loading: Promise<void> | null = null;

  /** Loads the list once; `force` reloads it (after a follow or an unfollow). */
  function load(force = false): Promise<void> {
    if (force) loading = null;
    loading ??= get("/api/sharing/follows").then(
      (page) => void (follows.value = page.items),
      (e: unknown) => {
        loading = null;
        throw e;
      },
    );
    return loading;
  }

  const bySlug = computed(() => new Map(follows.value.map((f) => [f.publisher.slug, f.publisher])));
  /** A followed space's name, else its slug. */
  const name = (slug: string) => bySlug.value.get(slug)?.name ?? slug;

  return { follows, load, name };
});
