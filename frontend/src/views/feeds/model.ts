import type { FeedArticles, FeedInput, FeedView } from "@/api/types";
import { buildPatch, type Patch } from "@/forms/patch";

export const FEED_ARTICLES: readonly FeedArticles[] = ["auto", "feed", "fetch"];

/** The feed form's values; an emptied interval resets it to the default (60). */
export type FeedModel = { url: string; title: string; interval: number | ""; enabled: boolean; articles: FeedArticles };

export const newFeed = (): FeedModel => ({ url: "", title: "", interval: 60, enabled: true, articles: "auto" });

export const toModel = (f: FeedView): FeedModel => ({
  url: f.url,
  title: f.title,
  interval: f.poll_interval_minutes,
  enabled: f.enabled,
  articles: f.articles,
});

const toInput = (m: FeedModel): Omit<FeedInput, "url"> => ({
  title: m.title,
  poll_interval_minutes: m.interval === "" ? null : m.interval,
  enabled: m.enabled,
  articles: m.articles,
});

/** The upsert body keyed by `url` (fixed when editing); `null` when an edit changes nothing. */
export function feedBody(original: FeedModel | null, edited: FeedModel): (Patch<FeedInput> & { url: string }) | null {
  const patch = buildPatch(original && toInput(original), toInput(edited));
  if (original && Object.keys(patch).length === 0) return null;
  return { url: (original ?? edited).url.trim(), ...patch };
}

/** A poll's fixed error text; `too_many_images` (which also disabled the feed) is explained. */
export const feedError = (error: string, t: (key: string) => string): string =>
  error === "too_many_images" ? t("feeds.tooManyImages") : error;
