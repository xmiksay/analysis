import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { i18n, setLocale } from "@/i18n";
import { createAppRouter } from "@/router";

async function mountApp(path: string) {
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  const wrapper = mount(App, { global: { plugins: [createPinia(), router, i18n] } });
  await flushPromises();
  return wrapper;
}

describe("App", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the app name and the API health", async () => {
    setLocale("en");
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ status: "ok" })))));
    const wrapper = await mountApp("/");
    expect(wrapper.find("h1").text()).toBe("Analysis");
    const health = wrapper.find("[data-test=health]");
    expect(health.attributes("data-state")).toBe("ok");
    expect(health.text()).toContain("Operational");
  });

  it("shows the database outage in Czech", async () => {
    setLocale("cs");
    vi.stubGlobal(
      "fetch",
      vi.fn(() => Promise.resolve(new Response(JSON.stringify({ code: "unavailable" }), { status: 503 }))),
    );
    const wrapper = await mountApp("/");
    expect(wrapper.find("[data-test=health]").text()).toContain("Databáze je nedostupná");
    expect(wrapper.find("button").text()).toBe("Ověřit znovu");
  });

  it("renders the not-found view for unknown client routes", async () => {
    setLocale("en");
    const wrapper = await mountApp("/no/such/page");
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
