import { defineStore } from "pinia";
import { ref } from "vue";
import type { Warning } from "@/api/types";

/**
 * The warnings of the last save (dropped unknown tags, unresolved internal links), shown on the page the form
 * went to until dismissed or left.
 */
export const useNoticeStore = defineStore("notice", () => {
  const warnings = ref<Warning[]>([]);
  /** The route path the notice belongs to. */
  const path = ref<string | null>(null);

  function show(at: string, list: readonly Warning[]): void {
    warnings.value = [...list];
    path.value = list.length ? at : null;
  }

  function dismiss(): void {
    warnings.value = [];
    path.value = null;
  }

  return { warnings, path, show, dismiss };
});
