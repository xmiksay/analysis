/**
 * The base host's origin seen from a space host `{slug}.{base}`: the context no longer carries it,
 * and every space host is exactly one label below the base host.
 */
export function baseOrigin({ protocol, host }: { protocol: string; host: string }): string {
  const dot = host.indexOf(".");
  return `${protocol}//${dot < 0 ? host : host.slice(dot + 1)}`;
}
