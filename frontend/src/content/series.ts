import type { Point } from "@/api/types";

/** The chart periods of a series page and of a topic's series (relative bounds, docs/api/series.md → Time grammar). */
export const PERIODS = ["-1m", "-6m", "-1y", "-5y", "all"] as const;
export type Period = (typeof PERIODS)[number];
/** A chart block's `bucket` (`auto`: every point while ≤ ~1000 fit). */
export const BUCKETS = ["auto", "none", "day", "week", "month"] as const;
export type ChartBucket = (typeof BUCKETS)[number];

export const seriesPath = (slug: string) => `/series/${slug}`;

/** A chart block's `style` (docs/api/series.md → Chart blocks). */
export type ChartStyle = "line" | "step" | "candle";

type ChartOptions = { period?: Period; bucket?: ChartBucket; style?: ChartStyle; bars?: readonly string[] };

/** The ```` ```chart ```` source drawing `slugs` over `period`; `bars`: field paths drawn as bars. */
export function chartSource(slugs: readonly string[], { period = "-1y", bucket = "auto", style = "line", bars = [] }: ChartOptions = {}): string {
  const lines = [`series: ${slugs.join(", ")}`];
  if (period !== "all") lines.push(`from: ${period}`);
  if (bucket !== "auto") lines.push(`bucket: ${bucket}`);
  if (style !== "line") lines.push(`style: ${style}`);
  if (bars.length) lines.push(`bars: ${bars.join(", ")}`);
  return `${lines.join("\n")}\n`;
}

/** A rate (unit `%`) changes by decision: it holds its value until the next point. */
export const lineStyle = (unit: string): ChartStyle => (unit.trim() === "%" ? "step" : "line");

/** A point with its OHLC: the series can be drawn as candles. */
export const hasOhlc = (p: Point | null | undefined): boolean => p?.open != null && p.high != null && p.low != null;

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
