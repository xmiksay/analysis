import type { LinkFrom, SearchKind } from "@/api/types";

/**
 * The SPA path of a record (docs/api/domain.md → Links). `key`: an analysis slug, a news or attachment id, an
 * overview page `{topic}/{page}`, a review its topic slug.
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
  }
}

export const topicPath = (slug: string) => `/topics/${slug}`;
export const pagePath = (topic: string, page?: string | null) =>
  page ? `/topics/${topic}/overview/${page}` : `/topics/${topic}/review`;
