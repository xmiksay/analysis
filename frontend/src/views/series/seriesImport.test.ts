import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import { mockApi, mountApp, pageCalls, spaceCtx, type Reply } from "@/test/helpers";
import { series } from "@/test/content";

const written = (n: number) => ({ body: { written: n, created: n, point_count: n } });

/** Pastes `text` and lets the parse delay pass. */
async function paste(wrapper: VueWrapper, text: string) {
  await wrapper.find("[data-test=text]").setValue(text);
  vi.advanceTimersByTime(300);
  await flushPromises();
}

const startButton = (wrapper: VueWrapper) => wrapper.find("[data-test=start]");

describe("CSV import", () => {
  beforeEach(() => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] }));
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("previews the rows, creates an unknown series on request and writes ≤ 10 000 points per request", async () => {
    const posts: Record<string, number[]> = {};
    const post = (slug: string) => (body: unknown) => {
      const n = (body as { points: unknown[] }).points.length;
      (posts[slug] ??= []).push(n);
      return written(n);
    };
    const creates: unknown[] = [];
    const fn = mockApi({
      "GET /api/series/old": { body: series("old") },
      "POST /api/series": (body) => {
        creates.push(body);
        return { status: 201, body: series("new", { name: "new", unit: "" }) };
      },
      "POST /api/series/old/points": post("old"),
      "POST /api/series/new/points": post("new"),
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    const rows = Array.from({ length: 10_001 }, (_, i) => `${new Date(Date.UTC(2000, 0, 1 + i)).toISOString().slice(0, 10)};${i}.5;${i < 2 ? "7" : ""}`);
    await paste(wrapper, `date;old;new\n${rows.join("\n")}\n`);
    expect(pageCalls(fn)).toEqual(["GET /api/series/old", "GET /api/series/new"]);
    expect(wrapper.find("[data-test=summary]").text()).toBe("Rows: 10,001 · series: 2 · separator ;");
    expect(wrapper.find("[data-test=column-old] [data-test=exists]").exists()).toBe(true);
    expect(wrapper.find("[data-test=column-new] [data-test=unknown]").exists()).toBe(true);
    expect(wrapper.findAll("[data-test=sample] tbody tr")).toHaveLength(10);
    expect(startButton(wrapper).text()).toBe("Import 10,003 points into 2 series");

    await startButton(wrapper).trigger("click");
    await flushPromises();
    expect(creates).toEqual([{ slug: "new", name: "new" }]);
    expect(posts).toEqual({ old: [10_000, 1], new: [2] });
    expect(wrapper.find("[data-test=result-old]").text()).toBe("old: written 10,001 (new 10,001) · points: 1");
    expect(wrapper.find("[data-test=result-new]").text()).toBe("new: created · written 2 (new 2) · points: 2");
    expect(wrapper.find("[data-test=progress]").text()).toContain("Points sent: 10,003 / 10,003");
  });

  it("parses pasted text once typing pauses", async () => {
    mockApi({ "GET /api/series/a": { body: series("a") } });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await wrapper.find("[data-test=text]").setValue("date,a\n2026-01-01,1\n");
    vi.advanceTimersByTime(200);
    await wrapper.find("[data-test=text]").setValue("date,a\n2026-01-01,2\n");
    vi.advanceTimersByTime(200);
    await flushPromises();
    expect(wrapper.find("[data-test=import-preview]").exists()).toBe(false);
    vi.advanceTimersByTime(100);
    await flushPromises();
    expect(wrapper.find("[data-test=sample] tbody td:last-child").text()).toBe("2");
  });

  it("checks a series prefilled by the link at once; pasted rows under its header can be imported", async () => {
    const fn = mockApi({ "GET /api/series/a": { body: series("a") }, "POST /api/series/a/points": written(1) });
    const { wrapper } = await mountApp("/import/series?series=a", spaceCtx("editor"));
    expect((wrapper.find("[data-test=text]").element as HTMLTextAreaElement).value).toBe("date,a\n");
    expect(pageCalls(fn)).toEqual(["GET /api/series/a"]);
    await paste(wrapper, "date,a\n2026-01-01,1\n");
    expect(startButton(wrapper).attributes("disabled")).toBeUndefined();
    await startButton(wrapper).trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).toEqual(["GET /api/series/a", "POST /api/series/a/points"]);
    expect(wrapper.find("[data-test=result-a]").text()).toBe("a: written 1 (new 1) · points: 1");
  });

  it("writes into a series created meanwhile (409) and reports a failed create", async () => {
    const fn = mockApi({
      "POST /api/series": (body): Reply =>
        (body as { slug: string }).slug === "raced"
          ? { status: 409, body: { code: "exists" } }
          : { status: 422, body: { code: "too_many_series" } },
      "POST /api/series/raced/points": written(1),
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await paste(wrapper, "date,raced,full\n2026-01-01,1,2\n");
    await startButton(wrapper).trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).not.toContain("POST /api/series/full/points");
    expect(wrapper.find("[data-test=result-raced]").text()).toBe(
      "raced: already existed (created meanwhile), points added to it · written 1 (new 1) · points: 1",
    );
    expect(wrapper.find("[data-test=result-raced] a").attributes("href")).toBe("/series/raced");
    expect(wrapper.find("[data-test=result-full] [data-test=result-error]").text()).toBe(
      "The space already has the maximum of 1000 series: delete some first.",
    );
    expect(wrapper.find("[data-test=column-raced] [data-test=exists]").exists()).toBe(true);
  });

  it("skips an unknown series when asked and reports a failed write", async () => {
    const fn = mockApi({
      "GET /api/series/old": { body: series("old") },
      "POST /api/series/old/points": { status: 422, body: { code: "too_many_points" } },
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await paste(wrapper, "date,old,new\n2026-01-01,1,2\n");
    await wrapper.find("[data-test=column-new] [data-test=skip]").setValue(true);
    expect(startButton(wrapper).text()).toBe("Import 1 points into 1 series");
    await startButton(wrapper).trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).not.toContain("POST /api/series");
    expect(wrapper.find("[data-test=result-old] [data-test=result-error]").text()).toBe(
      "The series would hold more than 1 000 000 points: nothing was written.",
    );
  });

  it("names the point the server refused", async () => {
    mockApi({
      "GET /api/series/a": { body: series("a") },
      "POST /api/series/a/points": { status: 422, body: { code: "validation", fields: { "points[1].ts": "invalid" } } },
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await paste(wrapper, "date,a\n2026-01-01,1\n2026-01-02T10:00:00Z,2.5\n");
    await startButton(wrapper).trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=result-a] [data-test=result-error]").text()).toBe(
      "The point 2026-01-02 10:00 UTC (2.5) was refused: The value is invalid.",
    );
  });

  it("lists the errors by line and writes nothing while there are any", async () => {
    mockApi({ "GET /api/series/a": { body: series("a") } });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await paste(wrapper, "date,a\n2026-01-01,1\n01.02.2026,2\n2026-01-03,x\n");
    expect(wrapper.findAll("[data-test=csv-error]").map((e) => e.text())).toEqual([
      'line 3: "01.02.2026" is not a date (YYYY-MM-DD) or an RFC 3339 time.',
      'line 4 · a: "x" is not a number.',
    ]);
    expect(startButton(wrapper).attributes("disabled")).toBeDefined();
  });

  it("refuses a file over 50 MiB", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    const file = new File(["date,a\n"], "big.csv");
    Object.defineProperty(file, "size", { value: 50 * 1024 * 1024 + 1 });
    const input = wrapper.find("[data-test=file]");
    Object.defineProperty(input.element, "files", { value: [file], configurable: true });
    await input.trigger("change");
    await flushPromises();
    expect(wrapper.find("[data-test=field-file] [data-test=field-error]").text()).toBe("The file is larger than 50 MiB: split it.");
    expect(wrapper.find("[data-test=import-preview]").exists()).toBe(false);
    expect(pageCalls(fn)).toEqual([]);
  });

  it("stops between batches when the page goes away", async () => {
    let answer: (r: Reply) => void = () => {};
    const fn = mockApi({
      "GET /api/series/a": { body: series("a") },
      "GET /api/series/b": { body: series("b") },
      "POST /api/series/a/points": () => new Promise<Reply>((resolve) => (answer = resolve)),
      "POST /api/series/b/points": written(1),
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await paste(wrapper, "date,a,b\n2026-01-01,1,2\n");
    await startButton(wrapper).trigger("click");
    await flushPromises();
    wrapper.unmount();
    answer(written(1));
    await flushPromises();
    expect(pageCalls(fn)).not.toContain("POST /api/series/b/points");
  });

  it("is the editors'", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/import/series", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
