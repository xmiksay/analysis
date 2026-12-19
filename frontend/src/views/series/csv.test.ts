import { describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import type { PointInput } from "@/api/types";
import { parseCsv, parseTime, parseValue, readRecords } from "./csv";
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

  it("detects the ; separator and strips a BOM; with ; a decimal comma is read (Czech Excel)", () => {
    const p = parseCsv("﻿Date;eur;b\n2026-01-02;24.5;-1,5e3\n2026-01-03;24,6;,5\n");
    expect(p.separator).toBe(";");
    expect(p.errors).toEqual([]);
    expect(p.points.eur).toEqual([
      { ts: "2026-01-02", value: 24.5 },
      { ts: "2026-01-03", value: 24.6 },
    ]);
    expect(p.points.b).toEqual([
      { ts: "2026-01-02", value: -1500 },
      { ts: "2026-01-03", value: 0.5 },
    ]);
    expect(parseCsv("date;a\n2026-01-02;1,5,5\n").errors).toEqual([{ line: 2, code: "value", column: "a", text: "1,5,5" }]);
  });

  it("refuses a decimal comma with the , separator", () => {
    expect(parseCsv('date,a\n2026-01-02,"24,6"\n').errors).toEqual([{ line: 2, code: "decimal_comma", column: "a", text: "24,6" }]);
  });

  it("reads quoted fields, also across lines, by records of any line end", () => {
    expect(readRecords('"2026-01-02","1.5",  "a ""b"""\r\nx;y\rz\n', ",")).toEqual({
      records: [
        { line: 1, fields: ["2026-01-02", "1.5", 'a "b"'] },
        { line: 2, fields: ["x;y"] },
        { line: 3, fields: ["z"] },
      ],
      open: null,
    });
    expect(readRecords('a,"two\r\nlines",b\nc', ",")).toEqual({
      records: [
        { line: 1, fields: ["a", "two\r\nlines", "b"] },
        { line: 3, fields: ["c"] },
      ],
      open: null,
    });
    expect(readRecords('a\n"open,1\nb', ",")).toEqual({ records: [{ line: 1, fields: ["a"] }], open: 2 });
    expect(parseCsv('date,a\n"2026-01-02","7"\n"2026-01-03,1\n').errors).toEqual([{ line: 3, code: "quote" }]);
    // A quoted date over two lines is not a date; the next row keeps its own line number.
    const p = parseCsv('date,a\r"2026-01-\r02",1\r2026-01-03,2');
    expect(p.errors).toEqual([{ line: 2, code: "date", text: "2026-01-\r02" }]);
    expect(p.sample.map((r) => r.line)).toEqual([4]);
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
    expect(parseTime("2016-12-31T23:59:60Z")).toBe("2016-12-31T23:59:60Z");
    expect(parseTime("2026-01-02T23:59:59-23:59")).toBe("2026-01-02T23:59:59-23:59");
    for (const bad of ["2026-01-02T24:00:00Z", "2026-01-02T10:60:00Z", "2026-01-02T10:00:61Z", "2026-01-02T10:00:00+24:00", "2026-01-02T10:00:00+01:60"]) {
      expect(parseTime(bad)).toBeNull();
    }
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
      { slug: "new", created: true, existed: false, written: 10_001, newPoints: 9_999, pointCount: 101, failed: false },
      { slug: "bad", created: false, existed: false, written: 0, newPoints: 0, pointCount: null, failed: true },
      { slug: "old", created: false, existed: false, written: 2, newPoints: 1, pointCount: 102, failed: false },
    ]);
    expect(progress.at(-1)).toBe(1);
  });

  it("writes into a series made meanwhile (create 409 exists); another create failure skips the series", async () => {
    const create = vi.fn(async (slug: string) => {
      if (slug === "raced") throw new ApiError(409, "exists");
      if (slug === "full") throw new ApiError(422, "too_many_series");
    });
    const write = vi.fn(async (_slug: string, batch: PointInput[]) => ({ written: batch.length, created: batch.length, point_count: batch.length }));
    const results = await runImport(
      [
        { slug: "raced", create: true, points: points(2) },
        { slug: "full", create: true, points: points(2) },
      ],
      { create, write },
    );
    expect(write.mock.calls.map(([slug]) => slug)).toEqual(["raced"]);
    expect(results[0]).toMatchObject({ slug: "raced", created: false, existed: true, written: 2 });
    expect(results[1]).toMatchObject({ slug: "full", created: false, existed: false, written: 0 });
    expect((results[1]!.error as ApiError).code).toBe("too_many_series");
  });

  it("names the point a 422 refused", async () => {
    const write = vi.fn(async () => {
      throw new ApiError(422, "validation", { "points[10000].ts": "invalid" });
    });
    const [r] = await runImport([{ slug: "a", create: false, points: points(10_001) }], { create: vi.fn(), write });
    // The first batch failed: its index is within that batch, beyond it there is none.
    expect(r!.point).toBeUndefined();
    const write2 = vi.fn(async () => {
      throw new ApiError(422, "validation", { "points[1].ts": "invalid" });
    });
    const [r2] = await runImport([{ slug: "a", create: false, points: points(3) }], { create: vi.fn(), write: write2 });
    expect(r2!.point).toEqual({ ts: "t1", value: 1 });
  });

  it("stops before the next request once aborted", async () => {
    const controller = new AbortController();
    const write = vi.fn(async (_slug: string, batch: PointInput[]) => {
      controller.abort();
      return { written: batch.length, created: batch.length, point_count: batch.length };
    });
    const results = await runImport(
      [
        { slug: "a", create: false, points: points(10_001) },
        { slug: "b", create: false, points: points(1) },
      ],
      { create: vi.fn(), write },
      () => {},
      controller.signal,
    );
    expect(write).toHaveBeenCalledTimes(1);
    expect(results).toEqual([{ slug: "a", created: false, existed: false, written: 10_000, newPoints: 10_000, pointCount: 10_000 }]);
  });
});
