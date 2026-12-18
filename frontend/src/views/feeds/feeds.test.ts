import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { FeedView } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { feed, page } from "@/test/content";
import { confirmIn, fieldError, submit } from "@/test/forms";
import { feedBody, newFeed, toModel } from "./model";

const lastPut = (fn: ReturnType<typeof mockApi>) =>
  JSON.parse(String(fn.mock.calls.filter(([, init]) => init?.method === "PUT").at(-1)?.[1]?.body)) as unknown;

describe("feed form body", () => {
  it("creates with the URL and the non-default fields", () => {
    expect(feedBody(null, { ...newFeed(), url: " https://x.cz/rss ", title: "" })).toEqual({
      url: "https://x.cz/rss",
      poll_interval_minutes: 60,
      enabled: true,
      articles: "auto",
    });
  });

  it("edits by the stored URL with only the changes; an emptied interval resets to the default", () => {
    const m = toModel(feed("f1"));
    expect(feedBody(m, { ...m })).toBeNull();
    expect(feedBody(m, { ...m, enabled: false, articles: "fetch" })).toEqual({ url: "https://x.cz/f1.xml", enabled: false, articles: "fetch" });
    expect(feedBody(m, { ...m, interval: "", title: "" })).toEqual({ url: "https://x.cz/f1.xml", poll_interval_minutes: null, title: null });
  });
});

describe("feeds page", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the feeds with their state and news link; a viewer gets no actions", async () => {
    mockApi({
      "GET /api/feeds": {
        body: page([
          feed("f1", { last_polled_at: "2026-12-03T12:00:00Z" }),
          feed("f2", { enabled: false, last_error: "too_many_images", last_error_at: "2026-12-03T12:00:00Z", consecutive_failures: 1 }),
        ]),
      },
    });
    const { wrapper } = await mountApp("/feeds", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=nav]").text()).toContain("Feeds");
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 2");
    const f1 = wrapper.find("[data-test=feed-f1]");
    expect(f1.text()).toContain("every 60 min");
    expect(f1.find("[data-test=feed-polled]").text()).toContain("last poll");
    expect(f1.find("[data-test=feed-news]").attributes("href")).toBe("/news?feed=f1");
    const f2 = wrapper.find("[data-test=feed-f2]");
    expect(f2.find("[data-test=feed-enabled]").text()).toBe("disabled");
    expect(f2.find("[data-test=feed-error]").text()).toContain("carried over 1000 images");
    expect(wrapper.find("[data-test=new-feed]").exists()).toBe(false);
    expect(wrapper.find("[data-test=feed-actions]").exists()).toBe(false);
  });

  it("creates a feed", async () => {
    const created: FeedView = feed("f9", { url: "https://y.cz/rss" });
    const fn = mockApi({ "GET /api/feeds": { body: page([]) }, "PUT /api/feeds": { status: 201, body: created } });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await wrapper.find("[data-test=new-feed]").trigger("click");
    await wrapper.find("[data-test=url]").setValue("https://y.cz/rss");
    await wrapper.find("[data-test=interval]").setValue("30");
    await wrapper.find("[data-test=articles]").setValue("feed");
    await submit(wrapper, "feed-form");
    expect(lastPut(fn)).toEqual({ url: "https://y.cz/rss", poll_interval_minutes: 30, enabled: true, articles: "feed" });
    expect(wrapper.find("[data-test=feed-form]").exists()).toBe(false);
    expect(wrapper.find("[data-test=feed-f9]").exists()).toBe(true);
  });

  it("edits a feed with only the changes and maps field errors", async () => {
    const fn = mockApi({
      "GET /api/feeds": { body: page([feed("f1")]) },
      "PUT /api/feeds": { status: 422, body: { code: "validation", fields: { poll_interval_minutes: "out_of_range" } } },
    });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await wrapper.find("[data-test=feed-f1] [data-test=edit]").trigger("click");
    expect(wrapper.find("[data-test=feed-form] [data-test=url]").exists()).toBe(false);
    await wrapper.find("[data-test=interval]").setValue("2");
    await wrapper.find("[data-test=enabled]").setValue(false);
    await submit(wrapper, "feed-form");
    expect(lastPut(fn)).toEqual({ url: "https://x.cz/f1.xml", poll_interval_minutes: 2, enabled: false });
    expect(fieldError(wrapper, "poll_interval_minutes")).toBe("The interval must be 5 to 1440 minutes.");
  });

  it("refuses a feed beyond the cap", async () => {
    mockApi({ "GET /api/feeds": { body: page([]) }, "PUT /api/feeds": { status: 422, body: { code: "too_many_feeds" } } });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await wrapper.find("[data-test=new-feed]").trigger("click");
    await wrapper.find("[data-test=url]").setValue("https://y.cz/rss");
    await submit(wrapper, "feed-form");
    expect(wrapper.find("[data-test=form-error]").text()).toBe("The space already has the maximum of 200 feeds.");
  });

  it("keeps unsaved edits when another feed's poll reloads the list", async () => {
    let reloaded = false;
    const fn = mockApi({
      "GET /api/feeds": () => ({ body: page([feed("f1"), feed("f2", { last_polled_at: reloaded ? "2026-12-03T12:00:00Z" : null })]) }),
      "POST /api/feeds/f2/poll": () => {
        reloaded = true;
        return { body: { new: 1, duplicates: 0, ignored: 0, skipped: 0, error: null } };
      },
      "PUT /api/feeds": { body: feed("f1", { title: "Renamed" }) },
    });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await wrapper.find("[data-test=feed-f1] [data-test=edit]").trigger("click");
    await wrapper.find("[data-test=feed-form] [data-test=title]").setValue("Renamed");
    await wrapper.find("[data-test=feed-f2] [data-test=poll]").trigger("click");
    await flushPromises();
    expect(calls(fn).filter((c) => c === "GET /api/feeds")).toHaveLength(2);
    expect((wrapper.find("[data-test=feed-form] [data-test=title]").element as HTMLInputElement).value).toBe("Renamed");
    await submit(wrapper, "feed-form");
    expect(lastPut(fn)).toEqual({ url: "https://x.cz/f1.xml", title: "Renamed" });
  });

  it("polls now, shows the result and reloads the feeds", async () => {
    const fn = mockApi({
      "GET /api/feeds": { body: page([feed("f1")]) },
      "POST /api/feeds/f1/poll": { body: { new: 3, duplicates: 2, ignored: 1, skipped: 0, error: null } },
    });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await wrapper.find("[data-test=poll]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=poll-result]").text()).toBe("New: 3, duplicates: 2, ignored: 1, skipped: 0.");
    expect(calls(fn).filter((c) => c === "GET /api/feeds")).toHaveLength(2);
  });

  it("explains a poll that failed or is already running", async () => {
    mockApi({
      "GET /api/feeds": { body: page([feed("f1"), feed("f2")]) },
      "POST /api/feeds/f1/poll": { body: { new: 0, duplicates: 0, ignored: 0, skipped: 0, error: "too_many_images" } },
      "POST /api/feeds/f2/poll": { status: 409, body: { code: "poll_in_progress" } },
    });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await wrapper.find("[data-test=feed-f1] [data-test=poll]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=poll-result]").text()).toContain("The poll failed: Disabled: the last poll's new items carried over 1000 images");
    await wrapper.find("[data-test=feed-f2] [data-test=poll]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=feed-f2] [data-test=poll-error]").text()).toBe("The feed is being polled right now. Try again in a moment.");
  });

  it("deletes a feed after confirmation", async () => {
    const fn = mockApi({ "GET /api/feeds": { body: page([feed("f1")]) }, "DELETE /api/feeds/f1": { status: 204 } });
    const { wrapper } = await mountApp("/feeds", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=feed-f1]");
    expect(calls(fn)).toContain("DELETE /api/feeds/f1");
    expect(wrapper.find("[data-test=feed-f1]").exists()).toBe(false);
  });
});
