import type { NewsQuery, NewsSummary, Topic } from "@/api/types";

/** The slugs of `slug` and its descendants; `null` when the topic is not in the loaded tree (unknown scope). */
export function topicScope(topics: readonly Topic[], slug: string): Set<string> | null {
  if (!topics.some((t) => t.slug === slug)) return null;
  const scope = new Set([slug]);
  for (let grew = true; grew; ) {
    grew = false;
    for (const t of topics) {
      if (t.parent && scope.has(t.parent) && !scope.has(t.slug)) {
        scope.add(t.slug);
        grew = true;
      }
    }
  }
  return scope;
}

/**
 * Whether a row still matches the list's filter on what a write here can change: status, topic (descendants
 * included, `scope` from `topicScope`; an unknown scope only fails a row left without topics) and tag. The other
 * filters (`q`, feed, domain, dates) are left to the server: a loaded row matched them when it was listed.
 */
export function matchesFilter(row: NewsSummary, query: NewsQuery, scope: ReadonlySet<string> | null): boolean {
  if (query.status && row.status !== query.status) return false;
  if (query.tag && !row.tags.includes(query.tag.trim().toLowerCase())) return false;
  if (query.topic) return scope ? row.topics.some((t) => scope.has(t)) : row.topics.length > 0;
  return true;
}
