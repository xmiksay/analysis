import { computed, ref, type Ref } from "vue";

type Page<T> = { items: T[]; total: number };

/**
 * A "load more" list: `load` starts over from offset 0, `more` appends the next page. Only the latest request's
 * answer (or failure) lands, so a quick filter change never shows an older one's results or errors. `key`
 * identifies an item: an appended page drops the items already shown.
 */
export function pagedList<T, Q extends object>(
  fetch: (query: Q & { offset: number; limit: number }) => Promise<Page<T>>,
  key: (item: T) => string,
  limit = 50,
) {
  const items = ref([]) as Ref<T[]>;
  const total = ref(0);
  let query = {} as Q;
  let seq = 0;
  /** A request of the latest `load` / `more` is in flight. */
  let pending = false;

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
  }

  function load(q: Q): Promise<void> {
    query = q;
    return fetchPage(0);
  }

  /** A no-op while a request is in flight: during a `load` it would page the old query's list. */
  const more = () => (pending ? Promise.resolve() : fetchPage(items.value.length));
  const hasMore = computed(() => items.value.length < total.value);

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
