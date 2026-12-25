import type { AnalysisRelevance, Impact, NewsStatus, SearchKind } from "@/api/types";

// The values of the filterable enums, in display order (the generated schema has types, not lists).
export const NEWS_STATUSES: readonly NewsStatus[] = ["new", "triaged", "ignored", "analyzed"];
export const NEWS_SORTS = ["published_desc", "published_asc"] as const;
export const ANALYSIS_STATUSES = ["active", "superseded", "retracted", "any"] as const;
export const RELEVANCES: readonly AnalysisRelevance[] = ["low", "normal", "high", "critical"];
export const IMPACTS: readonly Impact[] = ["positive", "negative", "neutral", "mixed"];
export const SEARCH_KINDS: readonly SearchKind[] = ["analysis", "news", "overview", "attachment", "topic", "digest"];

type ToneMap = Record<string, "slate" | "blue" | "green" | "amber" | "red">;

/** Badge colors per enum value. */
export const TONES = {
  newsStatus: { new: "blue", triaged: "slate", ignored: "slate", analyzed: "green" },
  articleStatus: { pending: "amber", ok: "green", failed: "red", none: "slate", skipped: "slate" },
  extractStatus: { ok: "green", failed: "red", none: "slate" },
  analysisStatus: { active: "green", superseded: "amber", retracted: "red" },
  relevance: { low: "slate", normal: "slate", high: "amber", critical: "red" },
  sourceRelevance: { ignore: "slate", low: "slate", normal: "slate", high: "amber", primary: "green" },
  impact: { positive: "green", negative: "red", neutral: "slate", mixed: "amber" },
} satisfies Record<string, ToneMap>;
