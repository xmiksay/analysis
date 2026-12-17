import { describe, expect, it } from "vitest";
import cs from "./cs.json";
import en from "./en.json";

type Tree = { [key: string]: string | Tree };

function leaves(tree: Tree, prefix = ""): [string, string][] {
  return Object.entries(tree).flatMap(([k, v]) => {
    const path = prefix ? `${prefix}.${k}` : k;
    return typeof v === "string" ? [[path, v] as [string, string]] : leaves(v, path);
  });
}

describe("locales", () => {
  it("cs and en have identical key sets", () => {
    const keys = (t: Tree) => leaves(t).map(([k]) => k).sort();
    expect(keys(cs).length).toBeGreaterThan(0);
    expect(keys(cs)).toEqual(keys(en));
  });

  it("has no empty messages", () => {
    for (const tree of [cs, en]) {
      expect(leaves(tree).filter(([, v]) => v.trim() === "")).toEqual([]);
    }
  });
});
