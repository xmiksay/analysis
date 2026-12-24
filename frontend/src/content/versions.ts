/** A version in a record's history list (overview page, review, skill). */
export type VersionItem = { id: string; created_at: string; author: { label: string }; current: boolean };

/** Where a version history reads from and restores to; `key` names the record (a new key starts over). */
export type VersionSource<D extends VersionItem> = {
  key: string;
  /** One page of the versions, newest first. */
  list: (offset: number, limit: number) => Promise<{ items: VersionItem[]; total: number }>;
  /** One version with its text. */
  get: (id: string) => Promise<D>;
  /** The text a version's diff compares. */
  text: (v: D) => string;
  /** Writes the version's text as the current one (editors); the record's store takes the answer. */
  restore: (id: string) => Promise<unknown>;
};

/** The most the API returns in one page of versions. */
export const VERSIONS_PAGE = 200;
