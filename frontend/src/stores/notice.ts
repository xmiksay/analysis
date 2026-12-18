import { defineStore } from "pinia";
import { ref } from "vue";
import type { Warning } from "@/api/types";

/**
 * What the last save has to tell, shown on the page the form went to until dismissed or left: its warnings
 * (dropped unknown tags, unresolved internal links), and `existed` when a create merged into a record made
 * meanwhile (the upsert answered 200, not 201).
 */
export const useNoticeStore = defineStore("notice", () => {
  const warnings = ref<Warning[]>([]);
  const existed = ref(false);
  /** The route path the notice belongs to. */
  const path = ref<string | null>(null);

  function show(at: string, list: readonly Warning[], merged = false): void {
    warnings.value = [...list];
    existed.value = merged;
    path.value = list.length || merged ? at : null;
  }

  function dismiss(): void {
    warnings.value = [];
    existed.value = false;
    path.value = null;
  }

  return { warnings, existed, path, show, dismiss };
});
