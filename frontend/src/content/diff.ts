import { diffLines } from "diff";

export type DiffLine = { kind: "add" | "del" | "same"; text: string };

/** A unified line diff of `before` → `after`, one entry per line. */
export function lineDiff(before: string, after: string): DiffLine[] {
  return diffLines(before, after).flatMap((change) => {
    const kind = change.added ? "add" : change.removed ? "del" : "same";
    const lines = change.value.replace(/\n$/, "").split("\n");
    return lines.map((text) => ({ kind, text }) as DiffLine);
  });
}
