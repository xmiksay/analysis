import { computed, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { readQuery, writeQuery } from "@/content/query";

/**
 * List filters kept in the URL query: `filters` reads them, `apply` pushes a new query, `onFilters` calls back
 * at once and whenever they change on this view's path (not while the route leaves for another view).
 */
export function useQueryFilters<K extends string>(keys: readonly K[]) {
  const route = useRoute();
  const router = useRouter();
  const path = route.path;
  const filters = computed(() => readQuery(route.query, keys));

  function apply(values: Partial<Record<K, string>>): Promise<unknown> {
    return router.push({ query: writeQuery(values) });
  }

  function onFilters(callback: (filters: Partial<Record<K, string>>) => void): void {
    watch(
      () => (route.path === path ? JSON.stringify(filters.value) : null),
      (key) => {
        if (key !== null) callback(filters.value);
      },
      { immediate: true },
    );
  }

  return { filters, apply, onFilters };
}
