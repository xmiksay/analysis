import { describe, expect, it } from "vitest";
import { ApiError } from "@/api/client";
import { flattenTree, buildTree, siblingsOf, subtreeSlugs } from "@/content/tree";
import { analysisView, topic } from "@/test/content";
import { newAnalysis, newsIdOf, toInput, toModel } from "@/views/analyses/model";
import { moveStep } from "./order";
import { buildPatch, isEmptyPatch, sameValue, splitList } from "./patch";
import { assertNewSlug, slugify } from "./slug";

describe("buildPatch", () => {
  type T = { title: string; summary: string; parent: string; tags: string[]; position: number };
  const stored: T = { title: "A", summary: "s", parent: "p", tags: ["x"], position: 2 };

  it("sends only the changed fields of an update", () => {
    expect(buildPatch(stored, { ...stored })).toEqual({});
    expect(buildPatch(stored, { ...stored, title: "B", position: 3 })).toEqual({ title: "B", position: 3 });
  });

  it("clears blank text with null and empties lists with []", () => {
    expect(buildPatch(stored, { ...stored, summary: "", parent: "  " })).toEqual({ summary: null, parent: null });
    expect(buildPatch(stored, { ...stored, tags: [] })).toEqual({ tags: [] });
    // A required field cleared is sent as null too: the server answers `422 required` on it.
    expect(buildPatch(stored, { ...stored, title: "" })).toEqual({ title: null });
  });

  it("sends a list as a whole when any element changed", () => {
    expect(buildPatch(stored, { ...stored, tags: ["x", "y"] })).toEqual({ tags: ["x", "y"] });
    expect(buildPatch({ ...stored, tags: ["x", "y"] }, { ...stored, tags: ["y", "x"] })).toEqual({ tags: ["y", "x"] });
  });

  it("creates with every filled field, leaving blanks and empty lists to the defaults", () => {
    expect(buildPatch(null, { title: "A", summary: "", parent: "", tags: [], position: 0 })).toEqual({ title: "A", position: 0 });
  });

  it("compares nested values structurally, blank as equal to null", () => {
    expect(sameValue([{ url: "u", title: null }], [{ url: "u", title: "" }])).toBe(true);
    expect(sameValue([{ url: "u" }], [{ url: "v" }])).toBe(false);
    expect(sameValue(stored, { ...stored })).toBe(true);
    expect(sameValue(stored, { ...stored, tags: [] })).toBe(false);
  });

  it("tells an update that changes nothing", () => {
    expect(isEmptyPatch(buildPatch(stored, { ...stored, summary: "s" }))).toBe(true);
    expect(isEmptyPatch(buildPatch(stored, { ...stored, summary: "" }))).toBe(false);
  });

  it("splits keyword text", () => {
    expect(splitList(" a, b ,\n c,, ")).toEqual(["a", "b", "c"]);
  });
});

describe("moveStep", () => {
  const items = [
    { key: "a", position: 0 },
    { key: "b", position: 0 },
    { key: "c", position: 0 },
  ];

  it("renumbers the siblings and returns only the changed ones", () => {
    expect(moveStep(items, "c", -1)).toEqual([
      { key: "c", position: 1 },
      { key: "b", position: 2 },
    ]);
    expect(moveStep([{ key: "a", position: 0 }, { key: "b", position: 1 }], "a", 1)).toEqual([
      { key: "b", position: 0 },
      { key: "a", position: 1 },
    ]);
  });

  it("does nothing past the ends or for an unknown key", () => {
    expect(moveStep(items, "a", -1)).toEqual([]);
    expect(moveStep(items, "c", 1)).toEqual([]);
    expect(moveStep(items, "zz", 1)).toEqual([]);
  });
});

describe("slugs", () => {
  it("suggests a slug from a title", () => {
    expect(slugify("Zadluženost USA — 2026!")).toBe("zadluzenost-usa-2026");
    expect(slugify("  --Ahoj--  ")).toBe("ahoj");
    expect(slugify("a".repeat(50) + " b", 40)).toBe("a".repeat(40));
  });

  it("refuses a missing or taken slug before a create", async () => {
    await expect(assertNewSlug("", () => false)).rejects.toEqual(new ApiError(422, "validation", { slug: "required" }));
    await expect(assertNewSlug("x", async () => true)).rejects.toEqual(new ApiError(422, "validation", { slug: "taken" }));
    await expect(assertNewSlug("x", () => false)).resolves.toBeUndefined();
  });
});

describe("topic tree helpers", () => {
  const tree = buildTree([
    topic("a", { position: 1 }),
    topic("b", { position: 0 }),
    topic("a1", { parent_id: "id-a", parent: "a" }),
    topic("a1x", { parent_id: "id-a1", parent: "a1" }),
  ]);

  it("flattens in display order with depths", () => {
    expect(flattenTree(tree).map((r) => `${r.topic.slug}:${r.depth}`)).toEqual(["b:0", "a:0", "a1:1", "a1x:2"]);
  });

  it("finds siblings and subtrees", () => {
    expect(siblingsOf(tree, "a").map((n) => n.topic.slug)).toEqual(["b", "a"]);
    expect(siblingsOf(tree, "a1x").map((n) => n.topic.slug)).toEqual(["a1x"]);
    expect([...subtreeSlugs(tree, "a")]).toEqual(["a", "a1", "a1x"]);
  });
});

describe("analysis form model", () => {
  it("leaves an untouched analysis unchanged and keeps a superseded status", () => {
    const a = analysisView("a", {
      status: "superseded",
      keywords: ["x", "y"],
      sources: [{ url: "https://x.cz/1", title: "", published_at: "2026-12-01T10:30:00Z", domain: "x.cz", relevance: "normal" }],
      news: [{ id: "n1", title: "N", url: "https://x.cz/n" }],
    });
    const m = toModel(a);
    expect(m.status).toBe("active");
    expect(buildPatch(toInput(m), toInput({ ...m, keywords: "x,y" }))).toEqual({});
  });

  it("writes the edited sources, keeping a stored time while its date is unchanged", () => {
    const a = analysisView("a", {
      sources: [{ url: "https://x.cz/1", title: "One", published_at: "2026-12-01T10:30:00Z", domain: "x.cz", relevance: "normal" }],
    });
    const m = toModel(a);
    const edited = { ...m, sources: [...m.sources, { url: " https://y.cz/2 ", title: "", date: "2026-12-02", at: null }] };
    expect(buildPatch(toInput(m), toInput(edited))).toEqual({
      sources: [
        { url: "https://x.cz/1", title: "One", published_at: "2026-12-01T10:30:00Z" },
        { url: "https://y.cz/2", title: null, published_at: "2026-12-02T00:00:00Z" },
      ],
    });
  });

  it("creates with the required enums and the picked topic", () => {
    const body = buildPatch(null, toInput({ ...newAnalysis(["t"]), title: "T", body: "B" }));
    expect(body).toEqual({
      title: "T",
      body: "B",
      relevance: "normal",
      impact: "neutral",
      confidence: "medium",
      status: "active",
      topics: ["t"],
    });
  });

  it("reads a news id from an id or a link", () => {
    const id = "0f8fad5b-d9cb-469f-a165-70867728950e";
    expect(newsIdOf(id)).toBe(id);
    expect(newsIdOf(` /news/${id.toUpperCase()} `)).toBe(id);
    expect(newsIdOf(`https://acme.analysis.sourcelab.cz/news/${id}#x`)).toBe(id);
    expect(newsIdOf("/news/42")).toBeNull();
    expect(newsIdOf("nope")).toBeNull();
  });
});
