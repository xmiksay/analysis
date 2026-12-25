import { computed, ref, type Ref } from "vue";

type Page<T> = { items: T[]; total: number };

/**
 * A "load more" list: `load` starts over from offset 0, `more` appends the next page. Only the latest request's
 * answer (or failure) lands, so a quick filter change never shows an older one's results or errors. `key`
 * identifies an item: an appended page drops the items already shown. `matching` counts the loaded items the server
 * still lists under the query (default: all): the next page's offset, so rows a write took out of the filter (kept
 * in place by the caller) do not shift it past items never shown.
 */
export function pagedList<T, Q extends object>(
  fetch: (query: Q & { offset: number; limit: number }) => Promise<Page<T>>,
  key: (item: T) => string,
  limit = 50,
  matching: (items: T[]) => number = (items) => items.length,
) {
  const items = ref([]) as Ref<T[]>;
  const total = ref(0);
  let query = {} as Q;
  let seq = 0;
  /** A request of the latest `load` / `more` is in flight. */
  let pending = false;
  /** Loaded items not `matching` when the last page came: its `total` already left them out. */
  const excludedAtFetch = ref(0);

  async function fetchPage(offset: number): Promise<void> {
    const mine = ++seq;
    pending = true;
    let page: Page<T>;
    try {
      page = await fetch({ ...query, offset, limit });
    } catch (e) {
      if (mine !== seq) return;
      throw e;
    } finally {
      if (mine === seq) pending = false;
    }
    if (mine !== seq) return;
    if (offset === 0) {
      items.value = page.items;
    } else {
      // Offset paging over live data: an item inserted ahead of the offset shifts the old ones into this page
      // (dropped here); one deleted ahead skips an item, which only a keyset cursor would avoid.
      const seen = new Set(items.value.map(key));
      items.value = [...items.value, ...page.items.filter((i) => !seen.has(key(i)))];
    }
    total.value = page.total;
    excludedAtFetch.value = items.value.length - matching(items.value);
  }

  function load(q: Q): Promise<void> {
    query = q;
    return fetchPage(0);
  }

  /** A no-op while a request is in flight: during a `load` it would page the old query's list. */
  const more = () => (pending ? Promise.resolve() : fetchPage(matching(items.value)));
  // The server lists `total` matching items, minus those taken out since its answer: more remain while the
  // matching ones shown are fewer — `matching < total - (excluded now - excludedAtFetch)`, simplified.
  const hasMore = computed(() => items.value.length < total.value + excludedAtFetch.value);

  return { items, total, hasMore, load, more };
}

/** Runs `fetch` and applies its answer only when no later call started meanwhile; a stale failure is dropped too. */
export function latestOnly() {
  let seq = 0;
  return async <T>(fetch: Promise<T>, apply: (value: T) => void): Promise<void> => {
    const mine = ++seq;
    let value: T;
    try {
      value = await fetch;
    } catch (e) {
      if (mine !== seq) return;
      throw e;
    }
    if (mine === seq) apply(value);
  };
}

/** The run just before `run` (runs are whole seconds): the `to` bound of the next older page. */
export function beforeRun(run: string): string {
  return new Date(Date.parse(run) - 1000).toISOString().replace(/\.\d{3}Z$/, "Z");
}

/**
 * A "load older" list keyed by `run`, newest first (`/api/digests`): `more` asks for the runs before the oldest
 * shown (`to`), a keyset cursor, so live inserts never shift a page. `total` is the first page's count of all
 * runs; `hasMore` follows the last page (its `total` counts what is left up to `to`). Only the latest request lands.
 */
export function runList<T extends { run: string }>(fetch: (query: { to?: string; limit: number }) => Promise<Page<T>>, limit = 50) {
  const items = ref([]) as Ref<T[]>;
  const total = ref(0);
  const hasMore = ref(false);
  let seq = 0;
  let pending = false;

  async function fetchPage(to?: string): Promise<void> {
    const mine = ++seq;
    pending = true;
    let page: Page<T>;
    try {
      page = await fetch(to ? { to, limit } : { limit });
    } catch (e) {
      if (mine !== seq) return;
      throw e;
    } finally {
      if (mine === seq) pending = false;
    }
    if (mine !== seq) return;
    if (to) {
      items.value = [...items.value, ...page.items];
    } else {
      items.value = page.items;
      total.value = page.total;
    }
    hasMore.value = page.total > page.items.length;
  }

  const load = () => fetchPage();
  /** A no-op while a request is in flight or with nothing shown. */
  function more(): Promise<void> {
    const oldest = items.value[items.value.length - 1];
    return pending || !oldest ? Promise.resolve() : fetchPage(beforeRun(oldest.run));
  }

  return { items, total, hasMore, load, more };
}
