import type { LinkFrom, SearchKind } from "@/api/types";

/**
 * The SPA path of a record (docs/api/domain.md → Links). `key`: an analysis slug, a news or attachment id, an
 * overview page `{topic}/{page}`, a review its topic slug, a digest its run (`YYYY-MM-DDTHH:MM:SSZ`).
 */
export function recordPath(kind: LinkFrom | SearchKind, key: string): string {
  switch (kind) {
    case "analysis":
      return `/analyses/${key}`;
    case "news":
      return `/news/${key}`;
    case "attachment":
      return `/attachments/${key}`;
    case "review":
      return `/topics/${key}/review`;
    case "topic":
      return `/topics/${key}`;
    case "overview":
    case "overview_page": {
      const [topic, page] = key.split("/");
      return `/topics/${topic}/overview/${page}`;
    }
    case "digest":
      return digestPath(key);
  }
}

export const digestPath = (run: string) => `/digests/${run}`;

export const topicPath = (slug: string) => `/topics/${slug}`;
export const pagePath = (topic: string, page?: string | null) =>
  page ? `/topics/${topic}/overview/${page}` : `/topics/${topic}/review`;

/**
 * A cross-space link path (`/@{space}/…`) as the server normalizes it in `cross_links[].path`: no fragment or
 * query, no trailing `/`, lowercase (the space slug and the fixed segments are case-insensitive, record slugs
 * lowercase already).
 */
export function crossLinkKey(href: string): string {
  return href.replace(/[?#].*$/, "").replace(/\/$/, "").toLowerCase();
}

/** The reader route of a followed space's record (`/@{space}/…`); `kind` one a space shares. */
export const sharedPath = (space: string, kind: SearchKind, key: string) => `/@${space}${recordPath(kind, key)}`;
