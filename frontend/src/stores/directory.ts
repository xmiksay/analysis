import { defineStore } from "pinia";
import { ref } from "vue";
import { get } from "@/api/client";
import type { PublicSpace } from "@/api/types";

/** The base host's directory of public spaces (`GET /api/directory`, no login). */
export const useDirectoryStore = defineStore("directory", () => {
  const spaces = ref<PublicSpace[]>([]);

  async function load(): Promise<void> {
    spaces.value = (await get("/api/directory")).items;
  }

  return { spaces, load };
});
