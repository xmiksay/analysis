import { defineStore } from "pinia";
import { ref } from "vue";
import { ApiError, get } from "@/api/client";

/** `unavailable`: the API answered but its database is down; `error`: no usable answer. */
export type HealthState = "loading" | "ok" | "unavailable" | "error";

export const useHealthStore = defineStore("health", () => {
  const state = ref<HealthState>("loading");

  async function check(): Promise<void> {
    state.value = "loading";
    try {
      await get("/api/health");
      state.value = "ok";
    } catch (e) {
      state.value = e instanceof ApiError && e.code === "unavailable" ? "unavailable" : "error";
    }
  }

  return { state, check };
});
