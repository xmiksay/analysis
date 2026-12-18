import { defineStore } from "pinia";
import { ref } from "vue";
import type { Warning } from "@/api/types";

/**
 * What the last save has to tell, shown on the page the form went to until dismissed or left: its warnings
 * (dropped unknown tags, unresolved internal links), and `existed` when a create merged into a record made
 * meanwhile (the upsert answered 200, not 201). `existedKey` is the message of `existed` (an upload of bytes the
 * space has is not a merge: it answers that attachment, unchanged).
 */
const EXISTED = "warnings.existed";

export const useNoticeStore = defineStore("notice", () => {
  const warnings = ref<Warning[]>([]);
  const existed = ref(false);
  const existedKey = ref(EXISTED);
  /** The route path the notice belongs to. */
  const path = ref<string | null>(null);

  function show(at: string, list: readonly Warning[], merged = false, mergedKey = EXISTED): void {
    warnings.value = [...list];
    existed.value = merged;
    existedKey.value = mergedKey;
    path.value = list.length || merged ? at : null;
  }

  function dismiss(): void {
    warnings.value = [];
    existed.value = false;
    path.value = null;
  }

  return { warnings, existed, existedKey, path, show, dismiss };
});
