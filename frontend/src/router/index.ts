import { createRouter, type RouteRecordRaw, type RouterHistory } from "vue-router";
import type { Role } from "@/api/types";
import { useContextStore } from "@/stores/context";
import NotFoundView from "@/views/NotFoundView.vue";

declare module "vue-router" {
  interface RouteMeta {
    /** The lowest space role that may open the route. */
    minRole?: Role;
  }
}

const notFound: RouteRecordRaw = { path: "/:pathMatch(.*)*", name: "not-found", component: NotFoundView };

const baseRoutes: RouteRecordRaw[] = [
  { path: "/", name: "home", component: () => import("@/views/base/HomeView.vue") },
  notFound,
];

const spaceRoutes: RouteRecordRaw[] = [
  { path: "/", redirect: { name: "members" } },
  // Open to non-members too: accepting is how they become one.
  { path: "/invite/:token", name: "invite", component: () => import("@/views/space/InviteView.vue"), props: true },
  { path: "/members", name: "members", component: () => import("@/views/space/MembersView.vue") },
  {
    path: "/invitations",
    name: "invitations",
    component: () => import("@/views/space/InvitationsView.vue"),
    meta: { minRole: "admin" },
  },
  { path: "/tokens", name: "tokens", component: () => import("@/views/space/TokensView.vue"), meta: { minRole: "admin" } },
  {
    path: "/settings",
    name: "settings",
    component: () => import("@/views/space/SettingsView.vue"),
    meta: { minRole: "admin" },
  },
  notFound,
];

/** One bundle serves both host kinds, so the route set follows `/api/context`'s `kind`. */
export function createAppRouter(history: RouterHistory, kind: "base" | "space") {
  const router = createRouter({ history, routes: kind === "space" ? spaceRoutes : baseRoutes });

  router.beforeEach((to) => {
    const min = to.meta.minRole;
    // A non-member gets the no-access page from the layout on every route but the invitation.
    if (!min || useContextStore().can(min)) return true;
    return { name: "not-found", params: { pathMatch: to.path.slice(1).split("/") }, replace: true };
  });

  return router;
}
