import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { Accepted, MySpace } from "@/api/types";

/** Base host: the caller's spaces and invitation acceptance. */
export const useSpacesStore = defineStore("spaces", () => {
  const mine = ref<MySpace[]>([]);

  async function loadMine(): Promise<void> {
    mine.value = await get("/api/spaces");
  }

  function accept(token: string): Promise<Accepted> {
    return send("post", "/api/invitations/{token}/accept", { params: { token } });
  }

  return { mine, loadMine, accept };
});
