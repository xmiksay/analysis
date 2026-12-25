import type { ChangeUnit, SeriesPolarity, SeriesSnapshotRow, Topic } from "@/api/types";
import type { TopicNode } from "./tree";

// The markets overview (`/markets`) and the dashboard's widget, over `GET /api/series/snapshot`.

/**
 * A group of the overview: a topic with the series placed under it, and its path from the root (the heading's
 * breadcrumb); `topic` null: the series without a known topic ("Other", last).
 */
export type MarketGroup = { topic: Topic | null; path: Topic[]; rows: SeriesSnapshotRow[] };

/**
 * The rows grouped along the topic tree, in tree order: a top-level topic whose subtree has series is a group,
 * a deeper topic only when series are placed right under it (with its breadcrumb). A series goes under each of its
 * most specific linked topics — a linked topic that is an ancestor of another of its links is skipped, so it never
 * repeats down one branch; linked to unrelated topics, it shows under each.
 */
export function groupRows(rows: readonly SeriesSnapshotRow[], tree: readonly TopicNode[]): MarketGroup[] {
  const parent = new Map<string, string | null>();
  const walk = (nodes: readonly TopicNode[], up: string | null) =>
    nodes.forEach((n) => {
      parent.set(n.topic.slug, up);
      walk(n.children, n.topic.slug);
    });
  walk(tree, null);
  const isAncestor = (a: string, of: string) => {
    for (let p = parent.get(of) ?? null; p; p = parent.get(p) ?? null) if (p === a) return true;
    return false;
  };

  const placed = new Map<string, SeriesSnapshotRow[]>();
  const other: SeriesSnapshotRow[] = [];
  for (const row of rows) {
    const linked = row.topics.map((t) => t.slug).filter((s) => parent.has(s));
    const specific = linked.filter((s) => !linked.some((o) => o !== s && isAncestor(s, o)));
    if (!specific.length) other.push(row);
    for (const s of specific) placed.set(s, [...(placed.get(s) ?? []), row]);
  }

  const groups: MarketGroup[] = [];
  const hasRows = (n: TopicNode): boolean => placed.has(n.topic.slug) || n.children.some(hasRows);
  const visit = (n: TopicNode, path: Topic[]) => {
    if (!hasRows(n)) return;
    const here = [...path, n.topic];
    if (!path.length || placed.has(n.topic.slug)) groups.push({ topic: n.topic, path: here, rows: placed.get(n.topic.slug) ?? [] });
    n.children.forEach((c) => visit(c, here));
  };
  tree.forEach((n) => visit(n, []));
  if (other.length) groups.push({ topic: null, path: [], rows: other });
  return groups;
}

/** The direction of a change: drawn as an arrow beside its color, never by color alone. */
export type Direction = "up" | "down" | "flat";
export const ARROWS: Record<Direction, string> = { up: "↑", down: "↓", flat: "→" };

/** How a change reads from the space's viewpoint: its color (the arrow tells the direction). */
export type Tone = "good" | "bad" | "neutral";

/**
 * The tone of a change of `dir` for a series of `polarity`: `up_good` makes a rise good and a fall bad, `up_bad` the
 * reverse; `neutral` and no change at all are neutral.
 */
export function changeTone(dir: Direction, polarity: SeriesPolarity): Tone {
  if (dir === "flat" || polarity === "neutral") return "neutral";
  return (dir === "up") === (polarity === "up_good") ? "good" : "bad";
}

/**
 * A change as read: its direction and the signed number with 2 decimals and its unit (`%`, or the percentage
 * points label `pp`); `null` for none.
 */
export function formatChange(value: number | null | undefined, unit: ChangeUnit, locale: string, pp: string): { dir: Direction; text: string } | null {
  if (value == null) return null;
  const dir: Direction = value > 0 ? "up" : value < 0 ? "down" : "flat";
  const n = Math.abs(value).toLocaleString(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const sign = dir === "up" ? "+" : dir === "down" ? "−" : "";
  return { dir, text: `${sign}${n} ${unit === "pp" ? pp : "%"}` };
}

/**
 * The SVG path of a sparkline of `values` in a `width` × `height` box (1 unit of padding): oldest left; a flat
 * series is a line across the middle; `null` under two values (nothing to draw).
 */
export function sparkPath(values: readonly number[], width: number, height: number): string | null {
  if (values.length < 2) return null;
  const pad = 1;
  const lo = Math.min(...values);
  const hi = Math.max(...values);
  const x = (i: number) => pad + (i * (width - 2 * pad)) / (values.length - 1);
  const y = (v: number) => (hi === lo ? height / 2 : pad + ((hi - v) * (height - 2 * pad)) / (hi - lo));
  const r = (n: number) => Math.round(n * 100) / 100;
  return values.map((v, i) => `${i ? "L" : "M"}${r(x(i))},${r(y(v))}`).join(" ");
}

/**
 * The overview's columns and the breakpoint each shows from (`null`: always) or hides from (`until`). A phone
 * (< 640 px) keeps name, last, 1d and a narrow sparkline right after it — the table then fits 360 px with no sideways
 * scroll —, `sm` adds 1m / 1y, `md` swaps the narrow sparkline for the wide one at the end, `lg` adds the rest.
 */
export const COLUMNS = [
  { key: "name", from: null },
  { key: "topic", from: "lg" },
  { key: "last", from: null },
  { key: "d1", from: null },
  { key: "sparkNarrow", from: null, until: "md" },
  { key: "m1", from: "sm" },
  { key: "y1", from: "sm" },
  { key: "y5", from: "lg" },
  { key: "range", from: "lg" },
  { key: "volume", from: "lg" },
  { key: "gap", from: "lg" },
  { key: "spark", from: "md" },
] as const;
export type ColumnKey = (typeof COLUMNS)[number]["key"];

// Whole class names: Tailwind only generates the ones it finds spelled out in the sources.
const SHOW_FROM = { sm: "hidden sm:table-cell", md: "hidden md:table-cell", lg: "hidden lg:table-cell" } as const;
const HIDE_FROM = { md: "md:hidden" } as const;

/** The cell classes of a column: hidden below its breakpoint, or from it on. */
export function columnClass(key: ColumnKey): string {
  const col = COLUMNS.find((c) => c.key === key);
  if (col && "until" in col) return HIDE_FROM[col.until];
  return col?.from ? SHOW_FROM[col.from] : "";
}

/** The narrow sparkline's box (a phone's column after 1d, the compact widgets), in px. */
export const NARROW_SPARK = { width: 60, height: 20 } as const;
