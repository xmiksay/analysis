import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { PageInput, PageView, ReviewInput, VersionView, Warning } from "@/api/types";
import type { VersionSource } from "@/content/versions";
import type { Patch } from "@/forms/patch";
import { latestOnly } from "./paged";

/** An overview page (`page` set) or a topic's review (`page` null). */
export type PageRef = { topic: string; page: string | null };

export const pageKey = (r: PageRef) => `${r.topic}/${r.page ?? ""}`;

/** The open overview page or review, and its version history's source. */
export const usePagesStore = defineStore("pages", () => {
  const current = ref<PageView | null>(null);
  const latest = latestOnly();

  async function load(r: PageRef): Promise<void> {
    if (current.value && pageKey({ topic: current.value.topic, page: current.value.slug ?? null }) !== pageKey(r)) {
      current.value = null;
    }
    const fetch = r.page
      ? get("/api/topics/{slug}/overview/{page}", { params: { slug: r.topic, page: r.page } })
      : get("/api/topics/{slug}/review", { params: { slug: r.topic } });
    await latest(fetch, (p) => (current.value = p));
  }

  /** The page's versions: listed, read, restored (the restore's answer becomes `current`). */
  function versions(r: PageRef): VersionSource<VersionView> {
    return {
      key: pageKey(r),
      list: (offset, limit) =>
        r.page
          ? get("/api/topics/{slug}/overview/{page}/versions", { params: { slug: r.topic, page: r.page }, query: { offset, limit } })
          : get("/api/topics/{slug}/review/versions", { params: { slug: r.topic }, query: { offset, limit } }),
      get: (id) =>
        r.page
          ? get("/api/topics/{slug}/overview/{page}/versions/{id}", { params: { slug: r.topic, page: r.page, id } })
          : get("/api/topics/{slug}/review/versions/{id}", { params: { slug: r.topic, id } }),
      text: (v) => v.body,
      restore: async (id) => {
        const sent = r.page
          ? send("post", "/api/topics/{slug}/overview/{page}/versions/{id}/restore", { params: { slug: r.topic, page: r.page, id } })
          : send("post", "/api/topics/{slug}/review/versions/{id}/restore", { params: { slug: r.topic, id } });
        let warnings: readonly Warning[] = [];
        // Through `latest`: a `load` still in flight must not overwrite the restored page.
        await latest(
          sent.then(({ warnings: w, ...view }) => ((warnings = w), view)),
          (v) => (current.value = v),
        );
        return warnings;
      },
    };
  }

  /** Upserts an overview page (`page` set) or the review; the answer is the new current version (`created`: 201). */
  async function save(r: PageRef, body: Patch<PageInput> | Patch<ReviewInput>) {
    const { status, body: saved } = r.page
      ? await sendStatus("put", "/api/topics/{slug}/overview/{page}", { params: { slug: r.topic, page: r.page }, body })
      : await sendStatus("put", "/api/topics/{slug}/review", { params: { slug: r.topic }, body: body as Patch<ReviewInput> });
    const { warnings: _, ...view } = saved;
    current.value = view;
    return { saved, created: status === 201 };
  }

  /** Only the page's position (no new version: summary and body are not sent). */
  async function setPosition(topic: string, page: string, position: number): Promise<void> {
    await send("put", "/api/topics/{slug}/overview/{page}", { params: { slug: topic, page }, body: { position } });
  }

  async function removePage(topic: string, page: string): Promise<void> {
    await send("delete", "/api/topics/{slug}/overview/{page}", { params: { slug: topic, page } });
    if (current.value?.topic === topic && current.value.slug === page) current.value = null;
  }

  return {
    current,
    versions,
    load,
    save,
    setPosition,
    removePage,
  };
});
