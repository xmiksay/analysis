import type { PointInput } from "@/api/types";

/**
 * The CSV of a points import: a header `date,<slug1>,<slug2>,…`, then one row per time. `date` is `YYYY-MM-DD`
 * (00:00 UTC) or an RFC 3339 timestamp; an empty cell is no point; the separator is `;` when the header has one,
 * else `,`; the decimal mark is `.`, with `;` also `,` (a Czech Excel export), no thousands separators. Fields may
 * be double-quoted (RFC 4180, newlines inside too); lines end in `\r\n`, `\n` or `\r`; a UTF-8 BOM is skipped.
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
const RFC3339 = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d{1,9})?(?:Z|[+-](\d{2}):(\d{2}))$/i;
const NUMBER = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/;
const COMMA_NUMBER = /^[+-]?(?:\d+(?:,\d*)?|,\d+)(?:[eE][+-]?\d+)?$/;
/** docs/api/series.md → Points: a finite value with |value| ≤ 1e300. */
const MAX_ABS = 1e300;
/** Rows kept in `sample`. */
export const SAMPLE_ROWS = 10;

/** A record of the text: `line` is where it starts (1-based); its fields trimmed. */
export type CsvRecord = { line: number; fields: string[] };

/**
 * The records of `text`, read character by character: a field opened by `"` runs to its closing quote (`""` is a
 * quote), across separators and line ends. `open`: the line of the record whose quote never closes (it and the
 * rest of the text are not read).
 */
export function readRecords(text: string, separator: string): { records: CsvRecord[]; open: number | null } {
  const records: CsvRecord[] = [];
  let line = 1;
  let start = 1;
  let fields: string[] = [];
  let field = "";
  let quoted = false;
  const endRecord = () => {
    fields.push(field);
    records.push({ line: start, fields: fields.map((f) => f.trim()) });
    fields = [];
    field = "";
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') {
        field += '"';
        i++;
      } else if (c === '"') {
        quoted = false;
      } else {
        field += c;
        if (c === "\n" || (c === "\r" && text[i + 1] !== "\n")) line++;
      }
    } else if (c === '"' && field.trim() === "") {
      field = "";
      quoted = true;
    } else if (c === separator) {
      fields.push(field);
      field = "";
    } else if (c === "\r" || c === "\n") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      endRecord();
      start = ++line;
    } else {
      field += c;
    }
  }
  if (quoted) return { records, open: start };
  if (field !== "" || fields.length) endRecord();
  return { records, open: null };
}

/** A real calendar day (`2026-02-30` is not). */
function isDay(y: string, m: string, d: string): boolean {
  const date = new Date(Date.UTC(Number(y), Number(m) - 1, Number(d)));
  return date.getUTCFullYear() === Number(y) && date.getUTCMonth() === Number(m) - 1 && date.getUTCDate() === Number(d);
}

/** The point time of a `date` cell as the server reads it, or `null` (every part checked: `Date` takes `24:00`). */
export function parseTime(cell: string): string | null {
  const day = DATE.exec(cell);
  if (day) return isDay(day[1]!, day[2]!, day[3]!) ? cell : null;
  const ts = RFC3339.exec(cell);
  if (!ts || !isDay(ts[1]!, ts[2]!, ts[3]!)) return null;
  const [h, m, s, oh = "0", om = "0"] = ts.slice(4);
  const ok = Number(h) <= 23 && Number(m) <= 59 && Number(s) <= 60 && Number(oh) <= 23 && Number(om) <= 59;
  return ok ? cell : null;
}

/** A value cell: a number, or the reason it is not one. `comma`: a decimal comma is accepted (the `;` separator). */
export function parseValue(cell: string, comma = false): number | Exclude<CsvErrorCode, "empty"> {
  const plain = NUMBER.test(cell);
  if (plain || (comma && COMMA_NUMBER.test(cell))) {
    const value = Number(plain ? cell : cell.replace(",", "."));
    return Number.isFinite(value) && Math.abs(value) <= MAX_ABS ? value : "out_of_range";
  }
  // `1,5`: a decimal comma with the `,` separator (a quoted cell).
  return /^[+-]?\d+,\d+$/.test(cell) ? "decimal_comma" : "value";
}

const isBlank = (r: CsvRecord) => r.fields.length === 1 && r.fields[0] === "";

export function parseCsv(input: string): ParsedCsv {
  const text = input.replace(/^\uFEFF/, "");
  const errors: CsvError[] = [];
  const out: ParsedCsv = { separator: ",", slugs: [], points: {}, rows: 0, sample: [], errors };
  const firstLine = text.split(/\r\n|\r|\n/).find((l) => l.trim() !== "");
  if (firstLine === undefined) {
    errors.push({ line: 1, code: "empty" });
    return out;
  }
  out.separator = firstLine.includes(";") ? ";" : ",";
  const { records, open } = readRecords(text, out.separator);
  const rows = records.filter((r) => !isBlank(r));
  const header = rows.shift();
  if (!header) {
    errors.push({ line: open ?? 1, code: open ? "quote" : "empty" });
    return out;
  }
  const names = header.fields;
  if (names[0]?.toLowerCase() !== "date") errors.push({ line: header.line, code: "header_date", text: names[0] ?? "" });
  const columns = names.slice(1);
  for (const slug of columns) {
    if (!SLUG.test(slug)) errors.push({ line: header.line, code: "header_slug", text: slug });
    else if (out.slugs.includes(slug)) errors.push({ line: header.line, code: "header_duplicate", text: slug });
    else out.slugs.push(slug);
  }
  if (errors.length) return out;
  for (const slug of out.slugs) out.points[slug] = [];
  const comma = out.separator === ";";

  for (const { line, fields: cells } of rows) {
    out.rows++;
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
      const value = parseValue(cell, comma);
      if (typeof value === "number") out.points[slug]!.push({ ts, value });
      else errors.push({ line, code: value, column: slug, text: cell });
    });
    if (errors.length === before && out.sample.length < SAMPLE_ROWS) {
      out.sample.push({ line, date: ts, cells: columns.map((_, c) => cells[c + 1] ?? "") });
    }
  }
  if (open) {
    out.rows++;
    errors.push({ line: open, code: "quote" });
  }
  return out;
}
