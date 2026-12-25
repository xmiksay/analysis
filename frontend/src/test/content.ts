import type {
  AnalysisSummary,
  AnalysisView,
  AttachmentSummary,
  AttachmentView,
  DigestSummary,
  DigestView,
  FeedView,
  NewsSummary,
  NewsView,
  PageView,
  Series,
  SeriesSnapshotRow,
  SeriesSummary,
  ShareSummary,
  ShareView,
  SourceView,
  Tag,
  Topic,
  TopicDetail,
  VersionSummary,
} from "@/api/types";

// Content fixtures for the reading views; each takes overrides.

const AT = "2026-12-03T12:00:00Z";
const links = { backlinks: [], backlinks_total: 0, linked_news: [], cross_links: [] };

export const topic = (slug: string, o: Partial<Topic> = {}): Topic => ({
  id: `id-${slug}`,
  slug,
  title: slug.toUpperCase(),
  description: "",
  parent: null,
  parent_id: null,
  position: 0,
  tags: [],
  series: [],
  created_at: AT,
  updated_at: AT,
  ...o,
});

export const tag = (slug: string, color = "#336699"): Tag => ({
  slug,
  name: `Tag ${slug}`,
  color,
  description: "",
  created_at: AT,
  updated_at: AT,
});

export const newsSummary = (id: string, o: Partial<NewsSummary> = {}): NewsSummary => ({
  id,
  title: `News ${id}`,
  url: `https://x.cz/${id}`,
  domain: "x.cz",
  summary: "",
  status: "new",
  article_status: "ok",
  published_at: AT,
  tags: [],
  topics: [],
  created_at: AT,
  updated_at: AT,
  ...o,
});

export const newsView = (id: string, o: Partial<NewsView> = {}): NewsView => ({
  ...newsSummary(id),
  ...links,
  canonical_url: `https://x.cz/${id}`,
  analyses: [],
  article_markdown: "The **article**.",
  article_source: "html",
  feed_id: null,
  guid: null,
  tags: [],
  ...o,
});

export const analysisSummary = (slug: string, o: Partial<AnalysisSummary> = {}): AnalysisSummary => ({
  slug,
  title: `Analysis ${slug}`,
  summary: "",
  status: "active",
  relevance: "normal",
  impact: "neutral",
  confidence: "medium",
  keywords: [],
  tags: [],
  topics: [],
  created_at: AT,
  updated_at: AT,
  ...o,
});

export const analysisView = (slug: string, o: Partial<AnalysisView> = {}): AnalysisView => ({
  ...analysisSummary(slug),
  ...links,
  body: "Body text.",
  news: [],
  sources: [],
  superseded_by: [],
  supersedes: null,
  tags: [],
  ...o,
});

export const topicDetail = (slug: string, o: Partial<TopicDetail> = {}): TopicDetail => ({
  topic: topic(slug),
  children: [],
  pages: [],
  review: { exists: false, stale: false, newer_analyses: 0, summary: null, tags: [], updated_at: null },
  series: [],
  backlinks: [],
  backlinks_total: 0,
  cross_links: [],
  ...o,
});

export const pageView = (topicSlug: string, slug: string | null, o: Partial<PageView> = {}): PageView => ({
  ...links,
  topic: topicSlug,
  kind: slug ? "page" : "review",
  slug,
  title: slug ? `Page ${slug}` : null,
  summary: "",
  body: "Page body.",
  position: 0,
  tags: [],
  stale: false,
  newer_analyses: 0,
  author: { label: "Ada" },
  version_id: "v2",
  version_at: AT,
  created_at: AT,
  ...o,
});

export const version = (id: string, current = false): VersionSummary => ({
  id,
  summary: "",
  current,
  author: { label: `author ${id}` },
  created_at: AT,
});

export const feed = (id: string, o: Partial<FeedView> = {}): FeedView => ({
  id,
  url: `https://x.cz/${id}.xml`,
  title: `Feed ${id}`,
  articles: "auto",
  enabled: true,
  poll_interval_minutes: 60,
  consecutive_failures: 0,
  next_poll_at: AT,
  created_at: AT,
  updated_at: AT,
  ...o,
});

export const source = (domain: string, o: Partial<SourceView> = {}): SourceView => ({
  domain,
  configured: true,
  relevance: "normal",
  images: "proxy",
  include: [],
  exclude: [],
  try_md_variant: false,
  user_agent: null,
  accept_language: null,
  fetch_articles: true,
  created_at: AT,
  updated_at: AT,
  ...o,
});

export const attachmentSummary = (id: string, o: Partial<AttachmentSummary> = {}): AttachmentSummary => ({
  id,
  title: `Attachment ${id}`,
  filename: `${id}.pdf`,
  content_type: "application/pdf",
  size: 2048,
  source: "upload",
  extract_status: "ok",
  file_deleted_at: null,
  tags: [],
  created_at: AT,
  updated_at: AT,
  ...o,
});

export const attachmentView = (id: string, o: Partial<AttachmentView> = {}): AttachmentView => ({
  ...attachmentSummary(id),
  ...links,
  description: "",
  sha256: "ab".repeat(32),
  created_by: { label: "Ada" },
  origin_url: null,
  extract_error: null,
  markdown: "Extracted **text**.",
  markdown_total: 19,
  next_offset: null,
  tags: [],
  ...o,
});

export const share = (id: string, o: Partial<ShareSummary> = {}): ShareSummary => ({
  id,
  token: `tok-${id}`,
  url: `https://analysis.example/s/tok-${id}`,
  kind: "analysis",
  key: "a",
  origin_path: "/analyses/a",
  title: "Analysis a",
  source_url: null,
  snapshot_at: AT,
  expires_at: null,
  last_used_at: null,
  created_by: { label: "Me", user_id: "u-me", token_id: null },
  created_at: AT,
  ...o,
});

export const shareView = (id: string, o: Partial<ShareSummary> = {}): ShareView => ({ ...share(id, o), markdown: "# Snapshot" });

export const page = <T>(items: T[]) => ({ items, total: items.length });

export const seriesSummary = (slug: string, o: Partial<SeriesSummary> = {}): SeriesSummary => ({
  slug,
  name: `Series ${slug}`,
  unit: "CZK",
  topics: [],
  point_count: 0,
  pinned: false,
  polarity: "neutral",
  updated_at: AT,
  ...o,
});

export const series = (slug: string, o: Partial<Series> = {}): Series => ({
  ...seriesSummary(slug),
  description: "",
  first: null,
  last: null,
  backlinks: [],
  backlinks_total: 0,
  created_at: AT,
  ...o,
});

export const snapshotRow = (series: string, o: Partial<SeriesSnapshotRow> = {}): SeriesSnapshotRow => ({
  series,
  name: `Series ${series}`,
  unit: "CZK",
  change_unit: "pct",
  last: { ts: "2026-12-20T00:00:00Z", value: 25 },
  pinned: false,
  polarity: "neutral",
  topics: [],
  ...o,
});

export const digestSummary = (run: string, o: Partial<DigestSummary> = {}): DigestSummary => ({
  run,
  title: `Digest ${run}`,
  summary: "",
  created_at: run,
  updated_at: run,
  ...o,
});

export const digestView = (run: string, o: Partial<DigestView> = {}): DigestView => ({
  ...digestSummary(run),
  ...links,
  body: "",
  pages: [],
  analyses: [],
  series: [],
  markets: { as_of: run, rows: [], total: 0, truncated: false },
  ...o,
});
