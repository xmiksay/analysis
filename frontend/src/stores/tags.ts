import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { Tag, TagInput } from "@/api/types";
import type { Patch } from "@/forms/patch";

/** The space's tags (never paginated), loaded once: list items carry tag slugs only, chips need names and colors. */
export const useTagsStore = defineStore("tags", () => {
  const tags = ref<Tag[]>([]);
  let loading: Promise<void> | null = null;

  /** Loads the tags once; `force` reloads them. */
  function load(force = false): Promise<void> {
    if (force) loading = null;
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

  /** `created`: the upsert answered 201. */
  async function save(slug: string, body: Patch<TagInput>): Promise<{ saved: Tag; created: boolean }> {
    const { status, body: tag } = await sendStatus("put", "/api/tags/{slug}", { params: { slug }, body });
    const rest = tags.value.filter((t) => t.slug !== tag.slug);
    tags.value = [...rest, tag].sort((a, b) => a.slug.localeCompare(b.slug));
    return { saved: tag, created: status === 201 };
  }

  async function remove(slug: string): Promise<void> {
    await send("delete", "/api/tags/{slug}", { params: { slug } });
    tags.value = tags.value.filter((t) => t.slug !== slug);
  }

  return { tags, load, bySlug, save, remove };
});
