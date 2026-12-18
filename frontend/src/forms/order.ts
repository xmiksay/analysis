export type Placed = { key: string; position: number };

/**
 * Moves `key` one step up (`-1`) or down (`1`) among `items` (in their display order) and numbers them 0, 1, …
 * Returns only the items whose position changes (one write each); empty when the move is not possible.
 * Renumbering, not swapping: siblings often share a position (every new topic starts at 0).
 */
export function moveStep(items: readonly Placed[], key: string, dir: -1 | 1): Placed[] {
  const from = items.findIndex((i) => i.key === key);
  const to = from + dir;
  if (from < 0 || to < 0 || to >= items.length) return [];
  const order = [...items];
  [order[from], order[to]] = [order[to]!, order[from]!];
  return order.flatMap((item, position) => (item.position === position ? [] : [{ key: item.key, position }]));
}
