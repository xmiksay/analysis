import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { ShareKind, ShareSaved, ShareSummary, ShareView, SharesQuery } from "@/api/types";
import { latestOnly, pagedList } from "./paged";

/** A record's shares are few (1000 per space in all): one page lists them. */
const RECORD_LIMIT = 200;

/** A share's list row: the view without its snapshot. */
export function toSummary(view: ShareView): ShareSummary {
  const summary: ShareSummary & { markdown?: string } = { ...view };
  delete summary.markdown;
  return summary;
}

/** The space's shares (the shares page, "load more") and the open record's (the share dialog), with the writes (docs/api/shares.md). */
export const useSharesStore = defineStore("shares", () => {
  const list = pagedList((query: SharesQuery) => get("/api/shares", { query }), (s) => s.id);
  /** The record the share dialog is open on, with its shares. */
  const record = ref<{ kind: ShareKind; key: string; items: ShareSummary[] } | null>(null);
  const latest = latestOnly();
  /** The record being loaded or shown, and the shares created for it since its load started. */
  let loading: { kind: ShareKind; key: string; created: ShareSummary[] } | null = null;

  async function loadRecord(kind: ShareKind, key: string): Promise<void> {
    if (record.value?.kind !== kind || record.value.key !== key) record.value = null;
    const mine = { kind, key, created: [] as ShareSummary[] };
    loading = mine;
    await latest(get("/api/shares", { query: { kind, key, limit: RECORD_LIMIT } }), (page) => {
      // A create that landed while the list was in flight may be missing from it: keep it, newest first.
      const listed = new Set(page.items.map((s) => s.id));
      record.value = { kind, key, items: [...mine.created.filter((s) => !listed.has(s.id)), ...page.items] };
    });
  }

  const ofRecord = (s: ShareSummary) => record.value?.kind === s.kind && record.value.key === s.key;

  /** A written share replaces its rows in both lists. */
  function apply(view: ShareView): void {
    const row = toSummary(view);
    const swap = (items: ShareSummary[]) => items.map((s) => (s.id === row.id ? row : s));
    list.items.value = swap(list.items.value);
    if (record.value) record.value.items = swap(record.value.items);
  }

  async function create(kind: ShareKind, key: string, expires_at: string | null): Promise<ShareSaved> {
    const saved = await send("post", "/api/shares", { body: { kind, key, expires_at } });
    const row = toSummary(saved.share);
    // Newest first in both lists.
    list.items.value = [row, ...list.items.value];
    list.total.value += 1;
    if (loading?.kind === row.kind && loading.key === row.key) loading.created.unshift(row);
    if (record.value && ofRecord(row)) record.value.items = [row, ...record.value.items];
    return saved;
  }

  /** A new snapshot of the record's current version under the same link. */
  async function refresh(id: string): Promise<ShareSaved> {
    const saved = await send("post", "/api/shares/{id}/refresh", { params: { id } });
    apply(saved.share);
    return saved;
  }

  /** `null`: never expires. */
  async function setExpiry(id: string, expires_at: string | null): Promise<void> {
    apply(await send("put", "/api/shares/{id}", { params: { id }, body: { expires_at } }));
  }

  /** Revoked: the link answers 404 at once. */
  async function revoke(id: string): Promise<void> {
    await send("delete", "/api/shares/{id}", { params: { id } });
    const before = list.items.value.length;
    list.items.value = list.items.value.filter((s) => s.id !== id);
    if (list.items.value.length < before) list.total.value = Math.max(0, list.total.value - 1);
    if (record.value) record.value.items = record.value.items.filter((s) => s.id !== id);
    if (loading) loading.created = loading.created.filter((s) => s.id !== id);
  }

  return { ...list, record, loadRecord, create, refresh, setExpiry, revoke };
});
