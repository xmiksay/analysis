import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get } from "@/api/client";
import type { Tag } from "@/api/types";

/** The space's tags (never paginated), loaded once: list items carry tag slugs only, chips need names and colors. */
export const useTagsStore = defineStore("tags", () => {
  const tags = ref<Tag[]>([]);
  let loading: Promise<void> | null = null;

  function load(): Promise<void> {
    loading ??= get("/api/tags").then(
      (page) => void (tags.value = page.items),
      (e: unknown) => {
        loading = null;
        throw e;
      },
    );
    return loading;
  }

  const bySlug = computed(() => new Map(tags.value.map((t) => [t.slug, t])));

  return { tags, load, bySlug };
});
