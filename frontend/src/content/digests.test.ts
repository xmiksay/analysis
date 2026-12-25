import { describe, expect, it } from "vitest";
import type { DigestPage } from "@/api/types";
import { dayKey } from "@/format";
import { digestDays, pageState, sameRun } from "./digests";

describe("digestDays", () => {
  it("groups runs (newest first) by their local day, the order kept", () => {
    const runs = ["2026-12-24T12:30:00Z", "2026-12-24T12:00:00Z", "2026-12-20T12:00:00Z", "2026-12-20T11:45:00Z"].map((run) => ({ run }));
    const days = digestDays(runs);
    expect(days.map((d) => d.day)).toEqual([dayKey(runs[0]!.run), dayKey(runs[2]!.run)]);
    expect(days.map((d) => d.items.map((i) => i.run))).toEqual([
      ["2026-12-24T12:30:00Z", "2026-12-24T12:00:00Z"],
      ["2026-12-20T12:00:00Z", "2026-12-20T11:45:00Z"],
    ]);
  });

  it("is empty without runs", () => expect(digestDays([])).toEqual([]));
});

describe("pageState", () => {
  const p = (o: Partial<DigestPage>): DigestPage => ({
    topic: "t",
    kind: "page",
    page: "p",
    title: "P",
    version_id: "v",
    version_at: "2026-12-24T12:00:00Z",
    current: true,
    ...o,
  });

  it.each([
    [{}, "current"],
    [{ current: false }, "outdated"],
    [{ current: false, version_at: null }, "versionGone"],
    [{ title: null, version_at: null, current: false }, "gone"],
  ] as const)("%o → %s", (o, state) => expect(pageState(p(o))).toBe(state));
});

describe("sameRun", () => {
  it("matches one instant however spelled", () => {
    expect(sameRun("2026-12-24T12:00:00Z", "2026-12-24T13:00:00+01:00")).toBe(true);
    expect(sameRun("2026-12-24T12:00:00Z", "2026-12-24T12:00:00.000Z")).toBe(true);
    expect(sameRun("2026-12-24T12:00:00Z", "2026-12-24T12:00:01Z")).toBe(false);
    expect(sameRun("2026-12-24T12:00:00Z", "2026-12-24T13:00:00.5+01:00")).toBe(true);
    expect(sameRun("2026-12-24T12:00:00Z", "2026-12-24t12:00:00z")).toBe(true);
    expect(sameRun("2026-12-24T12:00:00Z", "2026-12-24 13:00:00+01:00")).toBe(true);
    expect(sameRun("2026-12-24T12:00:00Z", " 2026-12-24 12:00:00.9z ")).toBe(true);
    expect(sameRun("x", "y")).toBe(false);
  });
});
