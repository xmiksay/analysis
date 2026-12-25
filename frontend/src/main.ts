import { createApp } from "vue";
import { createPinia } from "pinia";
import { createWebHistory } from "vue-router";
import App from "./App.vue";
import { i18n } from "./i18n";
import { setupPwa } from "./pwa";
import { createAppRouter } from "./router";
import { useContextStore } from "./stores/context";
import "./style.css";

async function boot() {
  document.documentElement.lang = i18n.global.locale.value;
  const pinia = createPinia();
  const app = createApp(App).use(pinia).use(i18n);
  // The route set depends on the host kind, so the context loads before the router exists.
  const context = useContextStore(pinia);
  await context.load();
  setupPwa(context.space);
  app.use(createAppRouter(createWebHistory(), context.kind)).mount("#app");
}

void boot();
