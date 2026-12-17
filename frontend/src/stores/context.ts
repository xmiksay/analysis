import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get, send } from "@/api/client";
import type { Context, Role, SpaceInfo } from "@/api/types";
import { goTo } from "@/navigate";
import { atLeast } from "@/roles";

/** `/api/context`: which host the SPA runs on, and on a space host who is logged in with which role. */
export const useContextStore = defineStore("context", () => {
  const ctx = ref<Context | null>(null);
  /** The boot request failed: nothing else can work. */
  const failed = ref(false);

  async function load(): Promise<void> {
    try {
      ctx.value = await get("/api/context");
      failed.value = false;
    } catch {
      failed.value = true;
    }
  }

  const kind = computed(() => ctx.value?.kind ?? "base");
  const isBase = computed(() => kind.value === "base");
  const isSpace = computed(() => kind.value === "space");
  const user = computed(() => ctx.value?.user ?? null);
  /** Present only on a space host and only for a member. */
  const space = computed(() => ctx.value?.space ?? null);
  const role = computed<Role | null>(() => ctx.value?.role ?? null);
  /** Roles come from the identity provider: members and invitations are not managed here. */
  const managedByIdp = computed(() => space.value?.managed_by_idp ?? false);

  const can = (min: Role) => atLeast(role.value, min);

  /** Login runs on this (space) host; the server accepts only a path to come back to. */
  function loginUrl(returnTo: string): string {
    return `/api/auth/login?return_to=${encodeURIComponent(returnTo)}`;
  }

  function setSpace(info: SpaceInfo): void {
    if (ctx.value) ctx.value.space = info;
  }

  async function logout(): Promise<void> {
    await send("post", "/api/auth/logout");
    goTo("/");
  }

  return { ctx, failed, load, kind, isBase, isSpace, user, space, role, managedByIdp, can, loginUrl, setSpace, logout };
});
