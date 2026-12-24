import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { Skill, SkillInput, SkillSummary, SkillVersionView } from "@/api/types";
import type { VersionSource } from "@/content/versions";
import type { Patch } from "@/forms/patch";
import { latestOnly } from "./paged";

/** A space has at most 200 skills (docs/api/domain.md → Skills): one page holds them all. */
const ALL = 200;

/** The skills list and the open skill. */
export const useSkillsStore = defineStore("skills", () => {
  const items = ref<SkillSummary[]>([]);
  const detail = ref<Skill | null>(null);
  const latest = latestOnly();

  async function load(): Promise<void> {
    items.value = (await get("/api/skills", { query: { limit: ALL } })).items;
  }

  async function loadDetail(slug: string): Promise<void> {
    if (detail.value?.slug !== slug) detail.value = null;
    await latest(get("/api/skills/{slug}", { params: { slug } }), (s) => (detail.value = s));
  }

  /** `created`: the upsert answered 201. */
  async function save(slug: string, body: Patch<SkillInput>): Promise<{ saved: Skill; created: boolean }> {
    const { status, body: skill } = await sendStatus("put", "/api/skills/{slug}", { params: { slug }, body });
    detail.value = skill;
    return { saved: skill, created: status === 201 };
  }

  /** The skill's versions: listed, read, restored (the restore's answer becomes `detail`). */
  function versions(slug: string): VersionSource<SkillVersionView> {
    return {
      key: slug,
      list: (offset, limit) => get("/api/skills/{slug}/versions", { params: { slug }, query: { offset, limit } }),
      get: (id) => get("/api/skills/{slug}/versions/{id}", { params: { slug, id } }),
      // The whole text: a version may change only the name or description.
      text: (v) => `${v.name}\n${v.description}\n\n${v.body}`,
      restore: async (id) => {
        // Through `latest`: a `loadDetail` still in flight must not overwrite the restored skill.
        await latest(send("post", "/api/skills/{slug}/versions/{id}/restore", { params: { slug, id } }), (s) => (detail.value = s));
        return [];
      },
    };
  }

  async function remove(slug: string): Promise<void> {
    await send("delete", "/api/skills/{slug}", { params: { slug } });
    items.value = items.value.filter((s) => s.slug !== slug);
    if (detail.value?.slug === slug) detail.value = null;
  }

  return { items, detail, load, loadDetail, save, versions, remove };
});
