import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import { runBulk } from "@/forms/bulk";
import { newsView } from "@/test/content";
import { newsBody, toModel } from "./model";
import { bulkBody, triageBody, triageModel, type TriageState } from "./triage";

const item = (o: Partial<TriageState> = {}): TriageState => ({ id: "n1", topics: ["a", "b"], tags: ["x"], status: "triaged", ...o });

describe("triage body", () => {
  it("sends nothing for an untouched item", () => {
    expect(triageBody(item(), triageModel(item()))).toEqual({});
  });

  it("sends only what changed: topics as a set, tags in order", () => {
    const i = item();
    expect(triageBody(i, { ...triageModel(i), topics: ["b", "a"] })).toEqual({});
    expect(triageBody(i, { ...triageModel(i), topics: ["a"] })).toEqual({ topics: ["a"] });
    expect(triageBody(i, { ...triageModel(i), topics: [] })).toEqual({ topics: [] });
    expect(triageBody(i, { ...triageModel(i), tags: ["x", "y"] })).toEqual({ tags: ["x", "y"] });
  });

  it("ignores and restores through the status, together with topics in one write", () => {
    expect(triageBody(item(), { ...triageModel(item()), ignored: true })).toEqual({ status: "ignored" });
    const ignored = item({ status: "ignored", topics: [] });
    expect(triageModel(ignored).ignored).toBe(true);
    expect(triageBody(ignored, { topics: ["c"], tags: ["x"], ignored: false })).toEqual({ topics: ["c"], status: "new" });
  });
});

describe("bulk body", () => {
  it("adds topics as the union with each item's own (the triage replaces the list)", () => {
    expect(bulkBody(item(), { kind: "addTopics", topics: ["b", "c"] })).toEqual({ topics: ["a", "b", "c"] });
    expect(bulkBody(item({ topics: [] }), { kind: "addTopics", topics: ["c"] })).toEqual({ topics: ["c"] });
    expect(bulkBody(item(), { kind: "addTopics", topics: ["a"] })).toBeNull();
  });

  it("ignores what is not ignored yet and restores only ignored items", () => {
    expect(bulkBody(item(), { kind: "ignore" })).toEqual({ status: "ignored" });
    expect(bulkBody(item({ status: "analyzed" }), { kind: "ignore" })).toEqual({ status: "ignored" });
    expect(bulkBody(item({ status: "ignored" }), { kind: "ignore" })).toBeNull();
    expect(bulkBody(item({ status: "ignored" }), { kind: "restore" })).toEqual({ status: "new" });
    expect(bulkBody(item({ status: "new" }), { kind: "restore" })).toBeNull();
  });
});

describe("bulk runner", () => {
  it("runs at most `concurrency` tasks at once, every item once", async () => {
    let inFlight = 0;
    let peak = 0;
    const seen: number[] = [];
    const progress: number[] = [];
    const summary = await runBulk(
      [1, 2, 3, 4, 5, 6, 7, 8, 9],
      async (n) => {
        inFlight++;
        peak = Math.max(peak, inFlight);
        await new Promise((r) => setTimeout(r, n % 3));
        seen.push(n);
        inFlight--;
        return n % 2 ? "done" : "unchanged";
      },
      { concurrency: 4, onProgress: (f) => progress.push(f) },
    );
    expect(peak).toBe(4);
    expect(seen.sort()).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9]);
    expect(progress).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9]);
    expect(summary).toEqual({ done: 5, unchanged: 4, failed: [] });
  });

  it("goes on past failures and reports them in the items' order", async () => {
    const e2 = new ApiError(409, "news_analyzed");
    const e4 = new ApiError(0, "network");
    const summary = await runBulk([1, 2, 3, 4], async (n) => {
      // The later item fails first.
      if (n === 2) await new Promise((r) => setTimeout(r, 5));
      if (n === 2) throw e2;
      if (n === 4) throw e4;
      return "done";
    });
    expect(summary.done).toBe(2);
    expect(summary.failed).toEqual([
      { item: 2, error: e2 },
      { item: 4, error: e4 },
    ]);
  });

  it("handles an empty selection", async () => {
    expect(await runBulk([], async () => "done")).toEqual({ done: 0, unchanged: 0, failed: [] });
  });
});

describe("manual news body", () => {
  it("creates with the URL and the filled fields", () => {
    const m = { url: " https://x.cz/a ", title: "T", summary: "", published: "", article: "Text", tags: ["x"] };
    expect(newsBody(null, m)).toEqual({ url: "https://x.cz/a", title: "T", article_markdown: "Text", tags: ["x"] });
  });

  it("edits by the stored URL, sending only changes; an emptied article is removed", () => {
    const stored = toModel(newsView("n1", { published_at: "2026-12-03T12:00:00Z", tags: [{ slug: "x", name: "X", color: "#000" }] }));
    expect(newsBody(stored, { ...stored })).toBeNull();
    expect(newsBody(stored, { ...stored, url: "https://other.cz", title: "New" })).toEqual({ url: "https://x.cz/n1", title: "New" });
    expect(newsBody(stored, { ...stored, article: "" })).toEqual({ url: "https://x.cz/n1", article_markdown: null });
    expect(newsBody(stored, { ...stored, published: "" })).toEqual({ url: "https://x.cz/n1", published_at: null });
  });
});
