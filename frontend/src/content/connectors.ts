import type { Connector, ConnectorInput, ConnectorKind, ConnectorTransform } from "@/api/types";

// A series' connector (docs/api/series.md → Connectors): the kinds, their params and the form model.

export const CONNECTOR_KINDS: readonly ConnectorKind[] = ["cnb_fx", "cnb_repo", "cnb_pribor", "csu_cpi", "ecb", "fred", "arad", "tiingo", "twelvedata"];
export const TRANSFORMS: readonly ConnectorTransform[] = ["none", "yoy_pct"];
/** The PRIBOR tenors `cnb_pribor` takes. */
export const TENORS = ["1d", "1w", "2w", "1m", "2m", "3m", "6m", "9m", "1y"] as const;

/** One param of a kind: a closed set is a select; `optional` falls back to the server's default. */
export type ParamSpec = { name: string; options?: readonly string[]; optional?: boolean; placeholder: string };

export const KIND_PARAMS: Record<ConnectorKind, readonly ParamSpec[]> = {
  cnb_fx: [{ name: "currency", placeholder: "EUR" }],
  cnb_repo: [],
  cnb_pribor: [{ name: "tenor", options: TENORS, placeholder: "3m" }],
  csu_cpi: [{ name: "index", optional: true, placeholder: "0" }],
  ecb: [{ name: "key", placeholder: "EST.B.EU000A2X2A25.WT" }],
  fred: [{ name: "id", placeholder: "DGS10" }],
  arad: [{ name: "indicator", placeholder: "" }],
  tiingo: [{ name: "symbol", placeholder: "NVDA" }],
  twelvedata: [{ name: "symbol", placeholder: "NVDA" }],
};

/** The form's connector: `kind` "" = none; `params` keeps every kind's typed values (a switch back finds them). */
export type ConnectorModel = { kind: ConnectorKind | ""; params: Record<string, string>; transform: ConnectorTransform };

export function connectorModel(c: Connector | null | undefined): ConnectorModel {
  if (!c) return { kind: "", params: {}, transform: "none" };
  const params = Object.fromEntries(Object.entries(c.params).map(([k, v]) => [k, String(v ?? "")]));
  return { kind: c.kind, params, transform: c.transform };
}

/** The write's `connector`: `null` without a kind; only the kind's params, trimmed, blanks left out. */
export function connectorInput(m: ConnectorModel): ConnectorInput | null {
  if (!m.kind) return null;
  const params: Record<string, string> = {};
  for (const { name } of KIND_PARAMS[m.kind]) {
    const v = m.params[name]?.trim();
    if (v) params[name] = v;
  }
  return { kind: m.kind, params, transform: m.transform };
}

/** A connector's params as `name: value`, in the kind's order. */
export function paramList(c: Connector): [string, string][] {
  return KIND_PARAMS[c.kind].filter(({ name }) => c.params[name] != null).map(({ name }) => [name, String(c.params[name])]);
}

/** After a started sync the series is read again once this much later (a short run is done by then). */
export const SYNC_REFRESH_MS = 5000;
