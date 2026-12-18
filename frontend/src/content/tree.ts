import type { Topic } from "@/api/types";

export interface TopicNode {
  topic: Topic;
  children: TopicNode[];
}

const byPositionThenTitle = (a: TopicNode, b: TopicNode) =>
  a.topic.position - b.topic.position || a.topic.title.localeCompare(b.topic.title);

/** `GET /api/topics`' flat list → the tree by `parent_id`; a topic whose parent is missing becomes a root. */
export function buildTree(topics: readonly Topic[]): TopicNode[] {
  const nodes = new Map(topics.map((topic) => [topic.id, { topic, children: [] as TopicNode[] }]));
  const roots: TopicNode[] = [];
  for (const node of nodes.values()) {
    const parent = node.topic.parent_id ? nodes.get(node.topic.parent_id) : undefined;
    (parent ? parent.children : roots).push(node);
  }
  const sort = (list: TopicNode[]) => {
    list.sort(byPositionThenTitle);
    list.forEach((n) => sort(n.children));
  };
  sort(roots);
  return roots;
}

/** Ids of the ancestors of the topic `slug`, nearest first (cycle-safe). */
export function ancestorIds(topics: readonly Topic[], slug: string): string[] {
  const byId = new Map(topics.map((t) => [t.id, t]));
  const out: string[] = [];
  let current = topics.find((t) => t.slug === slug);
  while (current?.parent_id && !out.includes(current.parent_id)) {
    out.push(current.parent_id);
    current = byId.get(current.parent_id);
  }
  return out;
}

/** The tree in display order with each topic's depth (0 = root), for indented selects. */
export function flattenTree(nodes: readonly TopicNode[], depth = 0): { topic: Topic; depth: number }[] {
  return nodes.flatMap((n) => [{ topic: n.topic, depth }, ...flattenTree(n.children, depth + 1)]);
}

/** The nodes under the same parent as `slug` (the roots for a root topic), in display order. */
export function siblingsOf(nodes: readonly TopicNode[], slug: string): TopicNode[] {
  if (nodes.some((n) => n.topic.slug === slug)) return [...nodes];
  for (const n of nodes) {
    const found = siblingsOf(n.children, slug);
    if (found.length) return found;
  }
  return [];
}

function findNode(nodes: readonly TopicNode[], slug: string): TopicNode | undefined {
  for (const n of nodes) {
    const found = n.topic.slug === slug ? n : findNode(n.children, slug);
    if (found) return found;
  }
  return undefined;
}

/** `slug` and the slugs of its whole subtree: a topic cannot move under any of them. */
export function subtreeSlugs(nodes: readonly TopicNode[], slug: string): Set<string> {
  const node = findNode(nodes, slug);
  return new Set([slug, ...(node ? flattenTree(node.children).map((f) => f.topic.slug) : [])]);
}
