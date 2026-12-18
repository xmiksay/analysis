import type { NewsStatus, TriageInput } from "@/api/types";
import { sameValue } from "@/forms/patch";

/** What the triage changes of an item, as stored (a list row or the detail; tags as slugs). */
export type TriageState = { id: string; topics: string[]; tags: string[]; status: NewsStatus };
/** The triage form's values: `ignored` on = ignore, off for an ignored item = restore. */
export type TriageModel = { topics: string[]; tags: string[]; ignored: boolean };

export const triageModel = (s: TriageState): TriageModel => ({
  topics: [...s.topics],
  tags: [...s.tags],
  ignored: s.status === "ignored",
});

export const sameSet = (a: readonly string[], b: readonly string[]) => {
  const set = new Set(a);
  return set.size === new Set(b).size && b.every((x) => set.has(x));
};

/**
 * The one triage write of an edit, a merge: only what changed is sent — topics (their order means nothing),
 * tags (in the picked order), and the status as `ignored` / `new` (restore) when the toggle moved.
 */
export function triageBody(item: TriageState, edited: TriageModel): TriageInput {
  const body: TriageInput = {};
  if (!sameSet(item.topics, edited.topics)) body.topics = edited.topics;
  if (!sameValue(item.tags, edited.tags)) body.tags = edited.tags;
  if (edited.ignored !== (item.status === "ignored")) body.status = edited.ignored ? "ignored" : "new";
  return body;
}

export type BulkAction = { kind: "addTopics"; topics: readonly string[] } | { kind: "ignore" } | { kind: "restore" };

/**
 * One item's write for a bulk action, or `null` when it would change nothing (no request is made). "Add topics"
 * merges: the item's own topics plus the new ones (the triage replaces the list). An item the server refuses
 * (ignoring an analyzed one) is still sent: its 409 is reported per item.
 */
export function bulkBody(item: TriageState, action: BulkAction): TriageInput | null {
  switch (action.kind) {
    case "addTopics": {
      // The loaded row's topics, as the endpoint only replaces the whole list: a change made since the row loaded
      // is overwritten. A server-side "add topics" would remove the race; until then this is the only way.
      const added = action.topics.filter((t) => !item.topics.includes(t));
      return added.length ? { topics: [...item.topics, ...added] } : null;
    }
    case "ignore":
      return item.status === "ignored" ? null : { status: "ignored" };
    case "restore":
      return item.status === "ignored" ? { status: "new" } : null;
  }
}
