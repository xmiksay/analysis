import type { DigestPage, DigestView, SharedDigest } from "@/api/types";
import { groupByDay } from "@/format";

/**
 * A run's instant in whole seconds, as the server keys it (a fraction is cut). The server takes any RFC 3339 form:
 * a lowercase `t` / `z` and a space for the `T` too, which `Date.parse` refuses, so the run is normalised first.
 */
const runSecond = (run: string) =>
  Math.floor(Date.parse(run.trim().replace(/^(\d{4}-\d{2}-\d{2})[ tT]/, "$1T").toUpperCase()) / 1000);

/** One run however it is spelled (`Z` or `+00:00`, fractions): a typed URL need not match the server's key. */
export const sameRun = (a: string, b: string) => a === b || runSecond(a) === runSecond(b);

/** The timeline of digests (newest run first): consecutive runs of one local day. */
export const digestDays = <T extends { run: string }>(items: readonly T[]) => groupByDay(items, (d) => d.run);

/**
 * How a linked page stands now: `gone` (the page was deleted), `versionGone` (the version the digest names was
 * pruned), `outdated` (a newer version exists), `current`.
 */
export type PageState = "gone" | "versionGone" | "outdated" | "current";

export function pageState(p: DigestPage): PageState {
  if (p.title == null) return "gone";
  if (p.version_at == null) return "versionGone";
  return p.current ? "current" : "outdated";
}

/** What the own and a followed space's digest share in their detail; the own one adds series and linked news. */
export type DigestContentData = Pick<SharedDigest, "summary" | "body" | "pages" | "analyses" | "markets" | "cross_links"> &
  Partial<Pick<DigestView, "series" | "linked_news">>;
