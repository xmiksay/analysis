import type { AnalysisInput, AnalysisRelevance, AnalysisView, Confidence, Impact } from "@/api/types";
import { splitList } from "@/forms/patch";

/** A cited source as edited: the date only (`YYYY-MM-DD`); `at` keeps the stored time while the date is unchanged. */
export type SourceRow = { url: string; title: string; date: string; at: string | null };
/** A linked news item: its id, and its title when known (an added one shows its id). */
export type NewsLink = { id: string; title: string };

/** The analysis form's values. */
export type AnalysisModel = {
  slug: string;
  title: string;
  summary: string;
  body: string;
  tags: string[];
  /** Comma / newline separated. */
  keywords: string;
  relevance: AnalysisRelevance;
  impact: Impact;
  confidence: Confidence;
  /** A write sets only these two; `superseded` is the system's (an omitted status keeps it). */
  status: "active" | "retracted";
  topics: string[];
  sources: SourceRow[];
  news: NewsLink[];
  supersedes: string;
};

export const CONFIDENCES: readonly Confidence[] = ["low", "medium", "high"];
export const WRITE_STATUSES = ["active", "retracted"] as const;

export function newAnalysis(topics: string[] = []): AnalysisModel {
  return {
    slug: "",
    title: "",
    summary: "",
    body: "",
    tags: [],
    keywords: "",
    relevance: "normal",
    impact: "neutral",
    confidence: "medium",
    status: "active",
    topics,
    sources: [],
    news: [],
    supersedes: "",
  };
}

export function toModel(a: AnalysisView): AnalysisModel {
  return {
    slug: a.slug,
    title: a.title,
    summary: a.summary,
    body: a.body,
    tags: a.tags.map((t) => t.slug),
    keywords: a.keywords.join(", "),
    relevance: a.relevance,
    impact: a.impact,
    confidence: a.confidence,
    status: a.status === "retracted" ? "retracted" : "active",
    topics: [...a.topics],
    sources: a.sources.map((s) => ({
      url: s.url,
      title: s.title ?? "",
      date: s.published_at?.slice(0, 10) ?? "",
      at: s.published_at ?? null,
    })),
    news: a.news.map((n) => ({ id: n.id, title: n.title })),
    supersedes: a.supersedes ?? "",
  };
}

/** The form's values as the write takes them (compared field by field with the stored record's: `buildPatch`). */
export function toInput(m: AnalysisModel): AnalysisInput {
  return {
    title: m.title,
    summary: m.summary,
    body: m.body,
    tags: m.tags,
    keywords: splitList(m.keywords),
    relevance: m.relevance,
    impact: m.impact,
    confidence: m.confidence,
    status: m.status,
    topics: m.topics,
    sources: m.sources.map((s) => ({
      url: s.url.trim(),
      title: s.title.trim() || null,
      published_at: s.date ? (s.at?.startsWith(s.date) ? s.at : `${s.date}T00:00:00Z`) : null,
    })),
    news: m.news.map((n) => n.id),
    supersedes: m.supersedes.trim(),
  };
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** A news id from what the user pastes: the id itself, its app path `/news/{id}` or a full link to it. */
export function newsIdOf(text: string): string | null {
  const t = text.trim();
  const id = /\/news\/([^/?#]+)/i.exec(t)?.[1] ?? t;
  return UUID.test(id) ? id.toLowerCase() : null;
}
