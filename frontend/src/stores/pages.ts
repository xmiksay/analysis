import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { PageInput, PageView, ReviewInput, VersionSummary, VersionView } from "@/api/types";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

/** An overview page (`page` set) or a topic's review (`page` null). */
export type PageRef = { topic: string; page: string | null };

export const pageKey = (r: PageRef) => `${r.topic}/${r.page ?? ""}`;

/** The most the API returns in one page of versions. */
export const VERSIONS_PAGE = 200;

function fetchVersions(q: PageRef & { offset: number; limit: number }) {
  const query = { offset: q.offset, limit: q.limit };
  return q.page
    ? get("/api/topics/{slug}/overview/{page}/versions", { params: { slug: q.topic, page: q.page }, query })
    : get("/api/topics/{slug}/review/versions", { params: { slug: q.topic }, query });
}

/** The open overview page or review, its version list and the version bodies opened so far. */
export const usePagesStore = defineStore("pages", () => {
  const current = ref<PageView | null>(null);
  const versionList = pagedList<VersionSummary, PageRef>(fetchVersions, (v) => v.id, VERSIONS_PAGE);
  let versionsOf = "";
  /** Version bodies by id; versions never change. */
  const bodies = new Map<string, VersionView>();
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

  /** Another page's list is cleared at once, not shown until the new one arrives. */
  async function loadVersions(r: PageRef): Promise<void> {
    if (versionsOf !== pageKey(r)) {
      versionsOf = pageKey(r);
      versionList.items.value = [];
      versionList.total.value = 0;
    }
    await versionList.load({ topic: r.topic, page: r.page });
  }

  /** The id of the version at `offset` (newest first), for the predecessor of the last one loaded. */
  async function versionIdAt(r: PageRef, offset: number): Promise<string | null> {
    const page = await fetchVersions({ ...r, offset, limit: 1 });
    return page.items[0]?.id ?? null;
  }

  async function version(r: PageRef, id: string): Promise<VersionView> {
    const cached = bodies.get(id);
    if (cached) return cached;
    const v = r.page
      ? await get("/api/topics/{slug}/overview/{page}/versions/{id}", { params: { slug: r.topic, page: r.page, id } })
      : await get("/api/topics/{slug}/review/versions/{id}", { params: { slug: r.topic, id } });
    bodies.set(id, v);
    return v;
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
    versions: versionList.items,
    versionsTotal: versionList.total,
    moreVersions: versionList.hasMore,
    loadVersions,
    loadMoreVersions: versionList.more,
    versionIdAt,
    load,
    version,
    save,
    setPosition,
    removePage,
  };
});
