import { describe, expect, it } from "vitest";
import { LOCALES, mergeLocales, messages, type Messages } from "@/i18n";

function leaves(tree: Messages, prefix = ""): [string, string][] {
  return Object.entries(tree).flatMap(([k, v]) => {
    const path = prefix ? `${prefix}.${k}` : k;
    return typeof v === "string" ? [[path, v] as [string, string]] : leaves(v, path);
  });
}

describe("locales", () => {
  it("merges the namespace files of every locale", () => {
    expect(Object.keys(messages).sort()).toEqual([...LOCALES].sort());
    expect(
      mergeLocales({ "../locales/cs/a.json": { x: "1" }, "../locales/cs/b.json": { y: "2" }, "../locales/en/a.json": { x: "3" } }),
    ).toEqual({ cs: { a: { x: "1" }, b: { y: "2" } }, en: { a: { x: "3" } } });
  });

  it("cs and en have identical namespaces and key sets", () => {
    const keys = (t: Messages) => leaves(t).map(([k]) => k).sort();
    expect(Object.keys(messages.cs).length).toBeGreaterThan(10);
    expect(Object.keys(messages.cs).sort()).toEqual(Object.keys(messages.en).sort());
    expect(keys(messages.cs)).toEqual(keys(messages.en));
  });

  it("has no empty messages", () => {
    for (const tree of Object.values(messages)) {
      expect(leaves(tree).filter(([, v]) => v.trim() === "")).toEqual([]);
    }
  });
});
