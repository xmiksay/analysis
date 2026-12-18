import type { NewsQuery } from "@/api/types";

export const NEWS_FILTERS = ["status", "topic", "feed", "domain", "tag", "q", "sort"] as const;
export type NewsFilters = Partial<Record<(typeof NEWS_FILTERS)[number], string>>;

/** The URL filters as the API query; enum values are passed as they are (an unknown one is the server's 400). */
export const newsQuery = (filters: NewsFilters): NewsQuery => filters as NewsQuery;
