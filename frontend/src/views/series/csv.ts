import type { PointInput } from "@/api/types";

/**
 * The CSV of a points import: a header `date,<slug1>,<slug2>,…`, then one row per time. `date` is `YYYY-MM-DD`
 * (00:00 UTC) or an RFC 3339 timestamp; an empty cell is no point; the decimal mark is `.` (no thousands
 * separators); the separator is `;` when the header has one, else `,`. Fields may be double-quoted (RFC 4180).
 */
export type CsvErrorCode =
  | "empty"
  | "header_date"
  | "header_slug"
  | "header_duplicate"
  | "columns"
  | "quote"
  | "date"
  | "value"
  | "decimal_comma"
  | "out_of_range";

/** `line`: 1-based in the text; `column`: the slug of the cell's column, if the error is a cell's. */
export type CsvError = { line: number; code: CsvErrorCode; column?: string; text?: string };

export type ParsedCsv = {
  separator: "," | ";";
  /** The header's series slugs, in column order. */
  slugs: string[];
  /** Each slug's points, in the file's order. */
  points: Record<string, PointInput[]>;
  /** Data rows read (blank lines not counted). */
  rows: number;
  /** The first valid rows as read, for a preview: the date and each column's cell. */
  sample: { line: number; date: string; cells: string[] }[];
  errors: CsvError[];
};

const SLUG = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const DATE = /^(\d{4})-(\d{2})-(\d{2})$/;
const RFC3339 = /^(\d{4})-(\d{2})-(\d{2})T\d{2}:\d{2}:\d{2}(?:\.\d{1,9})?(?:Z|[+-]\d{2}:\d{2})$/i;
const NUMBER = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/;
/** docs/api/series.md → Points: a finite value with |value| ≤ 1e300. */
const MAX_ABS = 1e300;
/** Rows kept in `sample`. */
export const SAMPLE_ROWS = 10;

/** The fields of one line; `null` when a quote is left open. */
export function splitLine(line: string, separator: string): string[] | null {
  const fields: string[] = [];
  let field = "";
  let quoted = false;
  for (let i = 0; i < line.length; i++) {
    const c = line[i]!;
    if (quoted) {
      if (c === '"' && line[i + 1] === '"') {
        field += '"';
        i++;
      } else if (c === '"') {
        quoted = false;
      } else {
        field += c;
      }
    } else if (c === '"' && field.trim() === "") {
      field = "";
      quoted = true;
    } else if (c === separator) {
      fields.push(field);
      field = "";
    } else {
      field += c;
    }
  }
  if (quoted) return null;
  fields.push(field);
  return fields.map((f) => f.trim());
}

/** A real calendar day (`2026-02-30` is not). */
function isDay(y: string, m: string, d: string): boolean {
  const date = new Date(Date.UTC(Number(y), Number(m) - 1, Number(d)));
  return date.getUTCFullYear() === Number(y) && date.getUTCMonth() === Number(m) - 1 && date.getUTCDate() === Number(d);
}

/** The point time of a `date` cell as the server reads it, or `null`. */
export function parseTime(cell: string): string | null {
  const day = DATE.exec(cell);
  if (day) return isDay(day[1]!, day[2]!, day[3]!) ? cell : null;
  const ts = RFC3339.exec(cell);
  if (ts && isDay(ts[1]!, ts[2]!, ts[3]!) && !Number.isNaN(new Date(cell).getTime())) return cell;
  return null;
}

/** A value cell: a number, or the reason it is not one. */
export function parseValue(cell: string): number | Exclude<CsvErrorCode, "empty"> {
  if (NUMBER.test(cell)) {
    const value = Number(cell);
    return Number.isFinite(value) && Math.abs(value) <= MAX_ABS ? value : "out_of_range";
  }
  // `1,5`: a decimal comma (only possible with the `;` separator, or quoted).
  return /^[+-]?\d+,\d+$/.test(cell) ? "decimal_comma" : "value";
}

export function parseCsv(text: string): ParsedCsv {
  const lines = text.replace(/^\uFEFF/, "").split(/\r?\n/);
  const errors: CsvError[] = [];
  const headerAt = lines.findIndex((l) => l.trim() !== "");
  const out: ParsedCsv = { separator: ",", slugs: [], points: {}, rows: 0, sample: [], errors };
  if (headerAt < 0) {
    errors.push({ line: 1, code: "empty" });
    return out;
  }
  const header = lines[headerAt]!;
  out.separator = header.includes(";") ? ";" : ",";
  const names = splitLine(header, out.separator);
  if (!names) {
    errors.push({ line: headerAt + 1, code: "quote" });
    return out;
  }
  if (names[0]?.toLowerCase() !== "date") errors.push({ line: headerAt + 1, code: "header_date", text: names[0] ?? "" });
  const columns = names.slice(1);
  for (const slug of columns) {
    if (!SLUG.test(slug)) errors.push({ line: headerAt + 1, code: "header_slug", text: slug });
    else if (out.slugs.includes(slug)) errors.push({ line: headerAt + 1, code: "header_duplicate", text: slug });
    else out.slugs.push(slug);
  }
  if (errors.length) return out;
  for (const slug of out.slugs) out.points[slug] = [];

  for (let i = headerAt + 1; i < lines.length; i++) {
    const line = i + 1;
    if (lines[i]!.trim() === "") continue;
    out.rows++;
    const cells = splitLine(lines[i]!, out.separator);
    if (!cells) {
      errors.push({ line, code: "quote" });
      continue;
    }
    // Fewer cells than columns: the missing trailing ones are empty.
    if (cells.length > names.length) {
      errors.push({ line, code: "columns", text: String(cells.length) });
      continue;
    }
    const ts = parseTime(cells[0]!);
    if (!ts) {
      errors.push({ line, code: "date", text: cells[0] });
      continue;
    }
    const before = errors.length;
    columns.forEach((slug, c) => {
      const cell = cells[c + 1] ?? "";
      if (cell === "") return;
      const value = parseValue(cell);
      if (typeof value === "number") out.points[slug]!.push({ ts, value });
      else errors.push({ line, code: value, column: slug, text: cell });
    });
    if (errors.length === before && out.sample.length < SAMPLE_ROWS) {
      out.sample.push({ line, date: ts, cells: columns.map((_, c) => cells[c + 1] ?? "") });
    }
  }
  return out;
}
