import { describe, expect, it } from "vitest";
import type { SnapshotTopic } from "@/api/types";
import { snapshotRow, topic } from "@/test/content";
import { changeTone, columnClass, COLUMNS, formatChange, groupRows, NARROW_SPARK, sparkPath } from "./markets";
import { buildTree } from "./tree";

const tp = (slug: string): SnapshotTopic => ({ slug, title: slug.toUpperCase() });

describe("markets grouping", () => {
  // trhy (position 1) › cnb › sazby; akcie (position 0); unrelated.
  const tree = buildTree([
    topic("trhy", { position: 1 }),
    topic("cnb", { parent_id: "id-trhy" }),
    topic("sazby", { parent_id: "id-cnb" }),
    topic("akcie", { position: 0 }),
    topic("empty", { position: 2 }),
  ]);
  const shape = (rows: Parameters<typeof groupRows>[0]) =>
    groupRows(rows, tree).map((g) => [g.path.map((t) => t.slug).join(" › ") || "other", g.rows.map((r) => r.series)]);

  it("follows the tree: top-level headings, subgroups with series of their own, other last", () => {
    expect(
      shape([
        snapshotRow("a", { topics: [tp("sazby")] }),
        snapshotRow("b", { topics: [tp("trhy")] }),
        snapshotRow("c", { topics: [] }),
        snapshotRow("d", { topics: [tp("akcie")] }),
        snapshotRow("e", { topics: [tp("gone")] }),
      ]),
    ).toEqual([
      ["akcie", ["d"]],
      ["trhy", ["b"]],
      ["trhy › cnb › sazby", ["a"]],
      ["other", ["c", "e"]],
    ]);
  });

  it("keeps a top-level heading without series of its own and skips empty branches", () => {
    expect(shape([snapshotRow("a", { topics: [tp("sazby")] })])).toEqual([
      ["trhy", []],
      ["trhy › cnb › sazby", ["a"]],
    ]);
    expect(shape([])).toEqual([]);
  });

  it("places a series under its most specific links: each unrelated one, not an ancestor of another", () => {
    expect(shape([snapshotRow("a", { topics: [tp("cnb"), tp("trhy"), tp("akcie")] })])).toEqual([
      ["akcie", ["a"]],
      ["trhy", []],
      ["trhy › cnb", ["a"]],
    ]);
  });
});

describe("markets formatting", () => {
  it("formats changes with a direction, sign and unit", () => {
    expect(formatChange(1.5, "pct", "en", "pp")).toEqual({ dir: "up", text: "+1.50 %" });
    expect(formatChange(-0.25, "pp", "en", "pp")).toEqual({ dir: "down", text: "−0.25 pp" });
    expect(formatChange(0, "pp", "cs", "p. b.")).toEqual({ dir: "flat", text: "0,00 p. b." });
    expect(formatChange(null, "pct", "en", "pp")).toBeNull();
    expect(formatChange(undefined, "pct", "en", "pp")).toBeNull();
  });

  it("colors a change by the series' polarity; no change and a neutral series stay neutral", () => {
    expect([changeTone("up", "up_good"), changeTone("down", "up_good"), changeTone("flat", "up_good")]).toEqual(["good", "bad", "neutral"]);
    expect([changeTone("up", "up_bad"), changeTone("down", "up_bad"), changeTone("flat", "up_bad")]).toEqual(["bad", "good", "neutral"]);
    expect([changeTone("up", "neutral"), changeTone("down", "neutral"), changeTone("flat", "neutral")]).toEqual(["neutral", "neutral", "neutral"]);
  });

  it("draws a sparkline in its box, oldest left; flat in the middle; nothing under two values", () => {
    expect(sparkPath([1, 3, 2], 10, 6)).toBe("M1,5 L5,1 L9,3");
    expect(sparkPath([2, 2], 10, 6)).toBe("M1,3 L9,3");
    expect(sparkPath([1], 10, 6)).toBeNull();
    expect(sparkPath([], 10, 6)).toBeNull();
  });

  it("keeps name, last, 1d and a narrow sparkline on a phone; 1m / 1y from sm, the wide sparkline from md, the rest from lg", () => {
    const always = COLUMNS.filter((c) => columnClass(c.key) === "").map((c) => c.key);
    expect(always).toEqual(["name", "last", "d1"]);
    // The narrow sparkline follows 1d and gives way to the wide one at md.
    const keys = COLUMNS.map((c) => c.key);
    expect(keys.indexOf("sparkNarrow")).toBe(keys.indexOf("d1") + 1);
    expect(columnClass("sparkNarrow")).toBe("md:hidden");
    expect(NARROW_SPARK.width).toBe(60);
    const from = (bp: string) => COLUMNS.filter((c) => columnClass(c.key) === `hidden ${bp}:table-cell`).map((c) => c.key);
    expect(from("sm")).toEqual(["m1", "y1"]);
    expect(from("md")).toEqual(["spark"]);
    expect(from("lg")).toEqual(["topic", "y5", "range", "volume", "gap"]);
  });
});
