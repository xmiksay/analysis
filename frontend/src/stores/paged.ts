import { computed, ref, type Ref } from "vue";

type Page<T> = { items: T[]; total: number };

/**
 * A "load more" list: `load` starts over from offset 0, `more` appends the next page. Only the latest request's
 * answer lands, so a quick filter change never shows an older one's results.
 */
export function pagedList<T, Q extends object>(fetch: (query: Q & { offset: number; limit: number }) => Promise<Page<T>>, limit = 50) {
  const items = ref([]) as Ref<T[]>;
  const total = ref(0);
  let query = {} as Q;
  let seq = 0;

  async function fetchPage(offset: number): Promise<void> {
    const mine = ++seq;
    const page = await fetch({ ...query, offset, limit });
    if (mine !== seq) return;
    items.value = offset === 0 ? page.items : [...items.value, ...page.items];
    total.value = page.total;
  }

  function load(q: Q): Promise<void> {
    query = q;
    return fetchPage(0);
  }

  const more = () => fetchPage(items.value.length);
  const hasMore = computed(() => items.value.length < total.value);

  return { items, total, hasMore, load, more };
}

/** Runs `fetch` and applies its answer only when no later call started meanwhile. */
export function latestOnly() {
  let seq = 0;
  return async <T>(fetch: Promise<T>, apply: (value: T) => void): Promise<void> => {
    const mine = ++seq;
    const value = await fetch;
    if (mine === seq) apply(value);
  };
}
