import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { analysisView, page, source } from "@/test/content";
import { arrive, confirmIn, fieldError, submit } from "@/test/forms";
import { SOURCE_DEFAULTS, sourceBody, toModel } from "./model";

const lastPut = (fn: ReturnType<typeof mockApi>) =>
  JSON.parse(String(fn.mock.calls.filter(([, init]) => init?.method === "PUT").at(-1)?.[1]?.body)) as unknown;

describe("source form body", () => {
  const stored = toModel(source("x.cz", { relevance: "high", include: ["main"], user_agent: "Bot/1" }));

  it("sends only the changed fields; blank text and empty lists clear", () => {
    expect(sourceBody(stored, { ...stored }, new Set())).toEqual({});
    expect(sourceBody(stored, { ...stored, include: ["main", "article"], user_agent: "" }, new Set())).toEqual({
      include: ["main", "article"],
      user_agent: null,
    });
    expect(sourceBody(stored, { ...stored, include: [] }, new Set())).toEqual({ include: [] });
  });

  it("sends a field reset to its default as null, unless it was changed again", () => {
    const reset = { ...stored, relevance: SOURCE_DEFAULTS.relevance, include: [] };
    expect(sourceBody(stored, reset, new Set(["relevance", "include"] as const))).toEqual({ relevance: null, include: null });
    expect(sourceBody(stored, { ...reset, relevance: "low" }, new Set(["relevance"] as const))).toEqual({ relevance: "low", include: [] });
  });
});

describe("sources pages", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the records with a relevance filter and loads more", async () => {
    const first = Array.from({ length: 50 }, (_, i) => source(`s${i}.cz`));
    const fn = mockApi({
      "GET /api/sources?offset=0&limit=50": { body: { items: first, total: 51 } },
      "GET /api/sources?offset=50&limit=50": { body: { items: [source("z.cz", { relevance: "ignore", fetch_articles: false })], total: 51 } },
      "GET /api/sources?relevance=ignore&offset=0&limit=50": { body: page([source("z.cz", { relevance: "ignore" })]) },
    });
    const { wrapper, router } = await mountApp("/sources", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=source-s0\\.cz] [data-test=source-news]").attributes("href")).toBe("/news?domain=s0.cz");
    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    expect(wrapper.findAll("[data-test=source-list] li")).toHaveLength(51);
    await wrapper.find("[data-test=filter-relevance]").setValue("ignore");
    await flushPromises();
    expect(router.currentRoute.value.query).toEqual({ relevance: "ignore" });
    expect(calls(fn)).toContain("GET /api/sources?relevance=ignore&offset=0&limit=50");
  });

  it("opens any domain by its normalized name, showing the defaults of one without a record; a viewer gets no actions", async () => {
    const defaults = { body: source("new.cz", { configured: false, created_at: null, updated_at: null }) };
    mockApi({ "GET /api/sources": { body: page([]) }, "GET /api/sources/www.new.cz": defaults, "GET /api/sources/new.cz": defaults });
    const { wrapper, router } = await mountApp("/sources", spaceCtx("viewer"));
    // The API normalizes the domain; the page moves to that name.
    await wrapper.find("[data-test=domain]").setValue(" www.New.cz ");
    await wrapper.find("[data-test=open-domain]").trigger("submit");
    await arrive(router, "/sources/new.cz");
    expect(wrapper.find("[data-test=heading]").text()).toBe("new.cz");
    expect(wrapper.find("[data-test=defaults]").exists()).toBe(true);
    expect(wrapper.find("[data-test=source-news]").attributes("href")).toBe("/news?domain=new.cz");
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
  });

  it("links an analysis's cited domains to their source page", async () => {
    mockApi({
      "GET /api/analyses/a": {
        body: analysisView("a", { sources: [{ url: "https://x.cz/1", title: "One", domain: "x.cz", relevance: "high", published_at: null }] }),
      },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=source-domain]").attributes("href")).toBe("/sources/x.cz");
  });

  it("refetches the domain's articles and tells how many", async () => {
    const fn = mockApi({ "GET /api/sources/x.cz": { body: source("x.cz") }, "POST /api/sources/x.cz/refetch": { body: { count: 7 } } });
    const { wrapper } = await mountApp("/sources/x.cz", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=actions] [data-test=refetch]");
    expect(calls(fn)).toContain("POST /api/sources/x.cz/refetch");
    expect(wrapper.find("[data-test=refetch-result]").text()).toBe("Articles queued for fetching: 7.");
  });

  it("explains a refetch refused for a source without fetching", async () => {
    mockApi({ "GET /api/sources/x.cz": { body: source("x.cz") }, "POST /api/sources/x.cz/refetch": { status: 409, body: { code: "fetch_disabled" } } });
    const { wrapper } = await mountApp("/sources/x.cz", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=actions] [data-test=refetch]");
    expect(wrapper.find("[data-test=action-error]").text()).toBe("Fetching articles is disabled for this source.");
  });

  it("deletes a record: the domain shows its defaults again", async () => {
    let deleted = false;
    const fn = mockApi({
      "GET /api/sources/x.cz": () => ({ body: source("x.cz", { configured: !deleted, relevance: deleted ? "normal" : "high" }) }),
      "DELETE /api/sources/x.cz": () => {
        deleted = true;
        return { status: 204 };
      },
    });
    const { wrapper } = await mountApp("/sources/x.cz", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=actions] [data-test=delete]");
    expect(calls(fn)).toContain("DELETE /api/sources/x.cz");
    expect(wrapper.find("[data-test=defaults]").exists()).toBe(true);
    expect(wrapper.find("[data-test=actions] [data-test=delete]").exists()).toBe(false);
  });
});

describe("source form", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is the editors'", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/sources/x.cz/edit", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });

  it("creates the record of a domain without one from the changed fields", async () => {
    const fn = mockApi({
      "GET /api/sources/new.cz": { body: source("new.cz", { configured: false }) },
      "PUT /api/sources/new.cz": (body) => ({ status: 201, body: source("new.cz", body as object) }),
    });
    const { wrapper, router } = await mountApp("/sources/new.cz/edit", spaceCtx("editor"));
    expect(wrapper.find("[data-test=defaults]").exists()).toBe(true);
    await wrapper.find("[data-test=images-link]").setValue(true);
    await wrapper.find("[data-test=selectors-exclude] [data-test=selector-add]").trigger("click");
    await wrapper.find("[data-test=selectors-exclude] [data-test=selector]").setValue("nav");
    await wrapper.find("[data-test=accept-language]").setValue("cs, en;q=0.8");
    await submit(wrapper, "source-form");
    await arrive(router, "/sources/new.cz");
    expect(lastPut(fn)).toEqual({ images: "link", exclude: ["nav"], accept_language: "cs, en;q=0.8" });
    expect(wrapper.find("[data-test=save-notice]").exists()).toBe(false);
  });

  it("offers storing the images, explaining the fallback without a storage", async () => {
    const fn = mockApi({
      "GET /api/sources/x.cz": { body: source("x.cz") },
      "PUT /api/sources/x.cz": (body) => ({ body: source("x.cz", body as object) }),
    });
    const { wrapper, router } = await mountApp("/sources/x.cz/edit", spaceCtx("editor"));
    const store = wrapper.find("[data-test=images-store]");
    expect(store.element.closest("label")!.textContent).toContain("Without a configured storage this behaves like the proxy");
    await store.setValue(true);
    await submit(wrapper, "source-form");
    await arrive(router, "/sources/x.cz");
    expect(lastPut(fn)).toEqual({ images: "store" });
  });

  it("moves a typed domain to the edit route of its normalized name", async () => {
    const fn = mockApi({ "GET /api/sources/WWW.x.cz": { body: source("x.cz") }, "GET /api/sources/x.cz": { body: source("x.cz") } });
    const { wrapper, router } = await mountApp("/sources/WWW.x.cz/edit", spaceCtx("editor"));
    await arrive(router, "/sources/x.cz/edit");
    expect(calls(fn)).toContain("GET /api/sources/x.cz");
    expect(wrapper.find("[data-test=source-form] h1").text()).toContain("x.cz");
  });

  it("labels a native control with <label for>, a composite group with plain text", async () => {
    mockApi({ "GET /api/sources/x.cz": { body: source("x.cz") } });
    const { wrapper } = await mountApp("/sources/x.cz/edit", spaceCtx("editor"));
    const ua = wrapper.find("[data-test=field-user_agent] > label");
    expect(ua.attributes("for")).toBe(wrapper.find("[data-test=user-agent]").attributes("id"));
    for (const name of ["images", "fetching", "include"]) {
      expect(wrapper.find(`[data-test=field-${name}] > label[for]`).exists(), name).toBe(false);
      expect(wrapper.find(`[data-test=field-${name}] > [data-test=field-label]`).exists(), name).toBe(true);
    }
  });

  it("shows the server's errors next to the selector rows they name", async () => {
    mockApi({
      "GET /api/sources/x.cz": { body: source("x.cz", { include: ["main", "article"] }) },
      "PUT /api/sources/x.cz": {
        status: 422,
        body: { code: "validation", fields: { "include[2]": "invalid_selector", "exclude[0]": "too_long", user_agent: "invalid" } },
      },
    });
    const { wrapper } = await mountApp("/sources/x.cz/edit", spaceCtx("editor"));
    const include = wrapper.find("[data-test=selectors-include]");
    await include.find("[data-test=selector-add]").trigger("click");
    await include.findAll("[data-test=selector]")[2]!.setValue("a:hover");
    await wrapper.find("[data-test=selectors-exclude] [data-test=selector-add]").trigger("click");
    await submit(wrapper, "source-form");
    expect(include.find("[data-test=selector-2] [data-test=selector-error]").text()).toContain("Not a supported selector");
    const row = include.find("[data-test=selector-2]");
    expect(row.find("[data-test=selector]").attributes("aria-describedby")).toBe(row.find("[data-test=selector-error]").attributes("id"));
    expect(include.find("[data-test=selector-0] [data-test=selector]").attributes("aria-describedby")).toBeUndefined();
    expect(include.find("[data-test=selector-0] [data-test=selector-error]").exists()).toBe(false);
    expect(wrapper.find("[data-test=selectors-exclude] [data-test=selector-0] [data-test=selector-error]").text()).toBe("The value is too long.");
    expect(fieldError(wrapper, "user_agent")).toBe("Use printable ASCII characters only.");
    expect(wrapper.find("[data-test=form-error]").text()).toBe("Check the entered values.");
  });

  it("resets a field to its default with null; removing a row sends the list", async () => {
    const fn = mockApi({
      "GET /api/sources/x.cz": { body: source("x.cz", { relevance: "ignore", fetch_articles: false, include: ["main", "article"] }) },
      "PUT /api/sources/x.cz": (body) => ({ body: source("x.cz", body as object) }),
    });
    const { wrapper, router } = await mountApp("/sources/x.cz/edit", spaceCtx("editor"));
    expect(wrapper.find("[data-test=reset-images]").exists()).toBe(false);
    await wrapper.find("[data-test=reset-relevance]").trigger("click");
    await wrapper.find("[data-test=reset-fetch_articles]").trigger("click");
    expect((wrapper.find("[data-test=relevance]").element as HTMLSelectElement).value).toBe("normal");
    expect(wrapper.find("[data-test=reset-relevance]").exists()).toBe(false);
    await wrapper.find("[data-test=selectors-include] [data-test=selector-remove]").trigger("click");
    await submit(wrapper, "source-form");
    await arrive(router, "/sources/x.cz");
    expect(lastPut(fn)).toEqual({ relevance: null, fetch_articles: null, include: ["article"] });
  });
});
