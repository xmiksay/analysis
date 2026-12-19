import type { SourceImages, SourceInput, SourceRelevance, SourceView } from "@/api/types";
import { buildPatch, sameValue, type Patch } from "@/forms/patch";

export const SOURCE_RELEVANCES: readonly SourceRelevance[] = ["ignore", "low", "normal", "high", "primary"];
export const SOURCE_IMAGES: readonly SourceImages[] = ["proxy", "store", "link"];
/** docs/api/ingest.md → Sources: at most 20 selectors per list. */
export const MAX_SELECTORS = 20;

/** The source form's values: every field of the record, headers as text ("" = none). */
export type SourceModel = {
  relevance: SourceRelevance;
  images: SourceImages;
  include: string[];
  exclude: string[];
  try_md_variant: boolean;
  user_agent: string;
  accept_language: string;
  fetch_articles: boolean;
};
export type SourceField = keyof SourceModel;

/** What a domain without a record has, and what `null` resets a field to. */
export const SOURCE_DEFAULTS: Readonly<SourceModel> = {
  relevance: "normal",
  images: "proxy",
  include: [],
  exclude: [],
  try_md_variant: false,
  user_agent: "",
  accept_language: "",
  fetch_articles: true,
};

export const toModel = (s: SourceView): SourceModel => ({
  relevance: s.relevance,
  images: s.images,
  include: [...s.include],
  exclude: [...s.exclude],
  try_md_variant: s.try_md_variant,
  user_agent: s.user_agent ?? "",
  accept_language: s.accept_language ?? "",
  fetch_articles: s.fetch_articles,
});

export const isDefault = (m: SourceModel, field: SourceField): boolean => sameValue(m[field], SOURCE_DEFAULTS[field]);

/**
 * The merge body: the changed fields; a field reset to its default (`resets`) and still at it is sent as `null`
 * (the server's default, not a copy of today's value). Selector rows are sent as edited, blank ones too, so the
 * server's `include[i]` errors point at the rows shown.
 */
export function sourceBody(original: SourceModel, edited: SourceModel, resets: ReadonlySet<SourceField>): Patch<SourceInput> {
  const body: Patch<SourceInput> = buildPatch(original, edited);
  for (const field of resets) {
    if (field in body && isDefault(edited, field)) body[field] = null;
  }
  return body;
}
