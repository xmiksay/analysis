import type { NewsInput, NewsView } from "@/api/types";
import { buildPatch, type Patch } from "@/forms/patch";
import { fromDateTimeLocal, toDateTimeLocal } from "@/format";

/** The manual news form's values; `published` is a `datetime-local` value, `article` the markdown. */
export type NewsModel = { url: string; title: string; summary: string; published: string; article: string; tags: string[] };

export const newNews = (): NewsModel => ({ url: "", title: "", summary: "", published: "", article: "", tags: [] });

export const toModel = (n: NewsView): NewsModel => ({
  url: n.url,
  title: n.title,
  summary: n.summary,
  published: n.published_at ? toDateTimeLocal(n.published_at) : "",
  article: n.article_markdown ?? "",
  tags: n.tags.map((t) => t.slug),
});

const toInput = (m: NewsModel): Omit<NewsInput, "url"> => ({
  title: m.title,
  summary: m.summary,
  published_at: fromDateTimeLocal(m.published),
  article_markdown: m.article,
  tags: m.tags,
});

/**
 * The upsert body: the URL is the key (a create's typed one, an edit's stored one), the rest a merge — an edit
 * sends what changed (a cleared article → `null`: no article), a create what is filled. `null` = nothing to send.
 */
export function newsBody(original: NewsModel | null, edited: NewsModel): (Patch<NewsInput> & { url: string }) | null {
  const patch = buildPatch(original && toInput(original), toInput(edited));
  if (original && Object.keys(patch).length === 0) return null;
  return { url: (original ?? edited).url.trim(), ...patch };
}
