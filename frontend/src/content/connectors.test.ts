import { describe, expect, it } from "vitest";
import { buildPatch } from "@/forms/patch";
import { connectorInput, connectorModel, KIND_PARAMS, paramList } from "./connectors";
import { chartSource, hasOhlc, lineStyle } from "./series";

describe("connectors", () => {
  it("names the params of each kind", () => {
    const names = Object.fromEntries(Object.entries(KIND_PARAMS).map(([k, ps]) => [k, ps.map((p) => p.name)]));
    expect(names).toEqual({
      cnb_fx: ["currency"],
      cnb_repo: [],
      cnb_pribor: ["tenor"],
      csu_cpi: ["index"],
      ecb: ["key"],
      fred: ["id"],
      arad: ["indicator"],
      tiingo: ["symbol"],
      twelvedata: ["symbol"],
    });
    expect(KIND_PARAMS.cnb_pribor[0]!.options).toContain("3m");
  });

  it("maps a stored connector to the model and back; none is null", () => {
    expect(connectorInput(connectorModel(null))).toBeNull();
    const m = connectorModel({ kind: "cnb_fx", params: { currency: "EUR" }, transform: "none" });
    expect(m).toEqual({ kind: "cnb_fx", params: { currency: "EUR" }, transform: "none" });
    expect(connectorInput(m)).toEqual({ kind: "cnb_fx", params: { currency: "EUR" }, transform: "none" });
  });

  it("sends only the chosen kind's params, trimmed, blanks left out", () => {
    const m = { kind: "fred" as const, params: { currency: "EUR", id: " DGS10 ", symbol: "" }, transform: "yoy_pct" as const };
    expect(connectorInput(m)).toEqual({ kind: "fred", params: { id: "DGS10" }, transform: "yoy_pct" });
    expect(connectorInput({ kind: "csu_cpi", params: { index: "  " }, transform: "none" })).toEqual({ kind: "csu_cpi", params: {}, transform: "none" });
    expect(connectorInput({ kind: "cnb_repo", params: { id: "x" }, transform: "none" })).toEqual({ kind: "cnb_repo", params: {}, transform: "none" });
  });

  it("is a merge field sent whole when changed, null when removed, left out when unchanged", () => {
    const stored = connectorInput(connectorModel({ kind: "fred", params: { id: "DGS10" }, transform: "none" }));
    const same = connectorInput({ kind: "fred", params: { id: "DGS10", symbol: "" }, transform: "none" });
    expect(buildPatch({ connector: stored }, { connector: same })).toEqual({});
    const changed = connectorInput({ kind: "fred", params: { id: "DGS2" }, transform: "none" });
    expect(buildPatch({ connector: stored }, { connector: changed })).toEqual({ connector: { kind: "fred", params: { id: "DGS2" }, transform: "none" } });
    expect(buildPatch({ connector: stored }, { connector: null })).toEqual({ connector: null });
    expect(buildPatch(null, { connector: null })).toEqual({});
  });

  it("lists the params in the kind's order", () => {
    expect(paramList({ kind: "cnb_pribor", params: { tenor: "3m" }, transform: "none" })).toEqual([["tenor", "3m"]]);
    expect(paramList({ kind: "cnb_repo", params: {}, transform: "none" })).toEqual([]);
  });
});

describe("chart sources", () => {
  it("adds style and bars only when not the defaults", () => {
    expect(chartSource(["a"])).toBe("series: a\nfrom: -1y\n");
    expect(chartSource(["r"], { style: "step" })).toBe("series: r\nfrom: -1y\nstyle: step\n");
    expect(chartSource(["nvda"], { period: "all", bucket: "week", style: "candle", bars: ["nvda.volume"] })).toBe(
      "series: nvda\nbucket: week\nstyle: candle\nbars: nvda.volume\n",
    );
  });

  it("draws % series as steps and knows OHLC points", () => {
    expect(lineStyle("%")).toBe("step");
    expect(lineStyle("CZK")).toBe("line");
    expect(lineStyle("")).toBe("line");
    expect(hasOhlc({ ts: "2026-01-01T00:00:00Z", value: 1, open: 1, high: 2, low: 0.5 })).toBe(true);
    expect(hasOhlc({ ts: "2026-01-01T00:00:00Z", value: 1, volume: 3 })).toBe(false);
    expect(hasOhlc(null)).toBe(false);
  });
});
