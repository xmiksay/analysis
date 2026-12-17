import { createApp } from "vue";
import { createPinia } from "pinia";
import { createWebHistory } from "vue-router";
import App from "./App.vue";
import { i18n } from "./i18n";
import { createAppRouter } from "./router";
import "./style.css";

document.documentElement.lang = i18n.global.locale.value;
createApp(App).use(createPinia()).use(createAppRouter(createWebHistory())).use(i18n).mount("#app");
