import { createRouter, type RouterHistory } from "vue-router";
import HomeView from "@/views/HomeView.vue";
import NotFoundView from "@/views/NotFoundView.vue";

export function createAppRouter(history: RouterHistory) {
  return createRouter({
    history,
    routes: [
      { path: "/", name: "home", component: HomeView },
      { path: "/:pathMatch(.*)*", name: "not-found", component: NotFoundView },
    ],
  });
}
