import { describe, expect, it, vi } from "vitest";
import type { PointInput } from "@/api/types";
import { parseCsv, parseTime, parseValue, splitLine } from "./csv";
import { BATCH, batches, runImport } from "./importer";

describe("CSV parser", () => {
  it("reads a header of series and one row per time, empty cells skipped", () => {
    const p = parseCsv("date,a,b-2\n2026-01-02,1.5,\n\n2026-01-03T10:30:00+01:00,,-2e3\r\n2026-01-04,3,4\n");
    expect(p.errors).toEqual([]);
    expect(p.separator).toBe(",");
    expect(p.slugs).toEqual(["a", "b-2"]);
    expect(p.rows).toBe(3);
    expect(p.points).toEqual({
      a: [
        { ts: "2026-01-02", value: 1.5 },
        { ts: "2026-01-04", value: 3 },
      ],
      "b-2": [
        { ts: "2026-01-03T10:30:00+01:00", value: -2000 },
        { ts: "2026-01-04", value: 4 },
      ],
    });
    expect(p.sample.map((r) => [r.line, r.date, r.cells])).toEqual([
      [2, "2026-01-02", ["1.5", ""]],
      [4, "2026-01-03T10:30:00+01:00", ["", "-2e3"]],
      [5, "2026-01-04", ["3", "4"]],
    ]);
  });

  it("detects the ; separator and strips a BOM; a decimal comma is an error", () => {
    const p = parseCsv("﻿Date;eur\n2026-01-02;24.5\n2026-01-03;24,6\n");
    expect(p.separator).toBe(";");
    expect(p.points.eur).toEqual([{ ts: "2026-01-02", value: 24.5 }]);
    expect(p.errors).toEqual([{ line: 3, code: "decimal_comma", column: "eur", text: "24,6" }]);
  });

  it("reads quoted fields", () => {
    expect(splitLine('"2026-01-02","1.5",  "a ""b"""', ",")).toEqual(["2026-01-02", "1.5", 'a "b"']);
    expect(splitLine('"open,1', ",")).toBeNull();
    expect(parseCsv('date,a\n"2026-01-02","7"\n"2026-01-03,1\n').errors).toEqual([{ line: 3, code: "quote" }]);
  });

  it("checks the header", () => {
    expect(parseCsv("").errors).toEqual([{ line: 1, code: "empty" }]);
    expect(parseCsv("time,a\n").errors).toEqual([{ line: 1, code: "header_date", text: "time" }]);
    expect(parseCsv("date,A b,a,a\n").errors).toEqual([
      { line: 1, code: "header_slug", text: "A b" },
      { line: 1, code: "header_duplicate", text: "a" },
    ]);
  });

  it("reports every bad row by line and keeps the good ones", () => {
    const p = parseCsv("date,a,b\n2026-02-30,1,2\n2026-03-01,x,1e301\n2026-03-02,1,2,3\n2026-03-03T10:00Z,1\n2026-03-04,5\n");
    expect(p.errors).toEqual([
      { line: 2, code: "date", text: "2026-02-30" },
      { line: 3, code: "value", column: "a", text: "x" },
      { line: 3, code: "out_of_range", column: "b", text: "1e301" },
      { line: 4, code: "columns", text: "4" },
      { line: 5, code: "date", text: "2026-03-03T10:00Z" },
    ]);
    // A short row: the missing trailing cells are empty.
    expect(p.points).toEqual({ a: [{ ts: "2026-03-04", value: 5 }], b: [] });
  });

  it("reads times and values as the server does", () => {
    expect(parseTime("2024-02-29")).toBe("2024-02-29");
    expect(parseTime("2023-02-29")).toBeNull();
    expect(parseTime("2026-01-02T03:04:05.123456Z")).toBe("2026-01-02T03:04:05.123456Z");
    expect(parseTime("2026-01-02 03:04:05Z")).toBeNull();
    expect(parseValue("-.5")).toBe(-0.5);
    expect(parseValue("1e300")).toBe(1e300);
    expect(parseValue("1 000")).toBe("value");
    expect(parseValue("NaN")).toBe("value");
    expect(parseValue("Infinity")).toBe("value");
  });
});

describe("import", () => {
  const points = (n: number): PointInput[] => Array.from({ length: n }, (_, i) => ({ ts: `t${i}`, value: i }));

  it("batches ≤ 10 000 points per write", () => {
    expect(batches(points(25_001)).map((b) => b.length)).toEqual([BATCH, BATCH, 5001]);
    expect(batches([])).toEqual([]);
  });

  it("creates, writes in batches, reports progress; a failure stops only its series", async () => {
    const write = vi.fn(async (slug: string, batch: PointInput[]) => {
      if (slug === "bad") throw new Error("nope");
      return { written: batch.length, created: batch.length - 1, point_count: 100 + batch.length };
    });
    const create = vi.fn(async () => undefined);
    const progress: number[] = [];
    const results = await runImport(
      [
        { slug: "new", create: true, points: points(10_001) },
        { slug: "bad", create: false, points: points(3) },
        { slug: "old", create: false, points: points(2) },
      ],
      { create, write },
      (done, total) => progress.push(done / total),
    );
    expect(create).toHaveBeenCalledTimes(1);
    expect(write.mock.calls.map(([slug, b]) => [slug, b.length])).toEqual([
      ["new", 10_000],
      ["new", 1],
      ["bad", 3],
      ["old", 2],
    ]);
    expect(results.map(({ error, ...r }) => ({ ...r, failed: !!error }))).toEqual([
      { slug: "new", created: true, written: 10_001, newPoints: 9_999, pointCount: 101, failed: false },
      { slug: "bad", created: false, written: 0, newPoints: 0, pointCount: null, failed: true },
      { slug: "old", created: false, written: 2, newPoints: 1, pointCount: 102, failed: false },
    ]);
    expect(progress.at(-1)).toBe(1);
  });
});
