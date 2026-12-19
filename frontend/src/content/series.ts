import type { Point } from "@/api/types";

/** The chart periods of a series page and of a topic's series (relative bounds, docs/api/series.md → Time grammar). */
export const PERIODS = ["-1m", "-6m", "-1y", "-5y", "all"] as const;
export type Period = (typeof PERIODS)[number];
/** A chart block's `bucket` (`auto`: every point while ≤ ~1000 fit). */
export const BUCKETS = ["auto", "none", "day", "week", "month"] as const;
export type ChartBucket = (typeof BUCKETS)[number];

export const seriesPath = (slug: string) => `/series/${slug}`;

/**
 * The ```` ```chart ```` source drawing `slugs` over `period`. `revision` > 0 adds a comment line: the server
 * caches a chart 60 s per source, so after a write of its points a new source draws the new data at once.
 */
export function chartSource(slugs: readonly string[], { period = "-1y", bucket = "auto", revision = 0 }: { period?: Period; bucket?: ChartBucket; revision?: number } = {}): string {
  const lines = [`series: ${slugs.join(", ")}`];
  if (period !== "all") lines.push(`from: ${period}`);
  if (bucket !== "auto") lines.push(`bucket: ${bucket}`);
  if (revision > 0) lines.push(`# revision ${revision}`);
  return `${lines.join("\n")}\n`;
}

const MIDNIGHT = /T00:00:00(?:\.0+)?(?:Z|[+-]00:00)$/;

/** A point's time in UTC (the series' own time): the date alone at 00:00 UTC (a plain-date point), else to the minute. */
export function formatPointTime(ts: string): string {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return ts;
  const iso = d.toISOString();
  if (MIDNIGHT.test(iso)) return iso.slice(0, 10);
  return `${iso.slice(0, 10)} ${iso.slice(11, 16)} UTC`;
}

/** A value in the reader's locale (up to 6 decimals), with the series' unit when it has one. */
export function formatValue(value: number, locale: string, unit = ""): string {
  const n = value.toLocaleString(locale, { maximumFractionDigits: 6 });
  return unit ? `${n} ${unit}` : n;
}

export const formatPoint = (p: Point, locale: string, unit = "") => `${formatValue(p.value, locale, unit)} · ${formatPointTime(p.ts)}`;
