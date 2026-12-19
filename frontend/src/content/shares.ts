import { ApiError, download } from "@/api/client";
import type { ShareKind, ShareSummary } from "@/api/types";
import { dayKey } from "@/format";

/** A share's expiry as picked: days from now, a custom day, or never. */
export type ExpiryChoice = "7" | "30" | "90" | "custom" | "never";

export const EXPIRY_CHOICES: readonly ExpiryChoice[] = ["7", "30", "90", "custom", "never"];
export const DEFAULT_EXPIRY: ExpiryChoice = "30";

/** The last second of `day` (`YYYY-MM-DD`, local time): the share is valid through that day, shown as that day. */
function endOfDay(day: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!m) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 23, 59, 59);
}

/**
 * The `expires_at` a choice means at `now`: an RFC 3339 time, `null` for never, `undefined` when a custom day is
 * missing, invalid or not in the future (the server would refuse it as `in_past`).
 */
export function expiryOf(choice: ExpiryChoice, customDay: string, now = new Date()): string | null | undefined {
  if (choice === "never") return null;
  if (choice === "custom") {
    const end = endOfDay(customDay);
    return end && end.getTime() > now.getTime() ? end.toISOString() : undefined;
  }
  return new Date(now.getTime() + Number(choice) * 86_400_000).toISOString();
}

/**
 * The `expires_at` to send, counted from now (not from when the form opened); a missing or past custom day is
 * refused the way the server would (`expires_at: in_past`).
 */
export function expiryToSend(choice: ExpiryChoice, customDay: string): string | null {
  const at = expiryOf(choice, customDay);
  if (at === undefined) throw new ApiError(422, "validation", { expires_at: "in_past" });
  return at;
}

/** A share's current expiry as a picker choice: never, or the custom day it ends on (local time). */
export function choiceOf(expiresAt: string | null): { choice: ExpiryChoice; day: string } {
  return expiresAt ? { choice: "custom", day: dayKey(expiresAt) } : { choice: "never", day: "" };
}

/** An expired share answers 404 in public; it is listed until the hourly cleanup deletes it. */
export const isExpired = (s: Pick<ShareSummary, "expires_at">, now = new Date()): boolean =>
  !!s.expires_at && new Date(s.expires_at).getTime() <= now.getTime();

/** Hands `blob` to the browser as a file download named `name`. */
export function saveFile(blob: Blob, name: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.rel = "noopener";
  document.body.append(a);
  a.click();
  a.remove();
  // Some browsers read the object URL after `click` returns: keep it a while.
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** A PDF's file name: the server's, else the title; always ending in `.pdf` (the export is never anything else). */
export function pdfName(filename: string | null, title: string): string {
  const name = (filename ?? title).replace(/[/\\]/g, "-").trim() || "document";
  return /\.pdf$/i.test(name) ? name : `${name}.pdf`;
}

/** Downloads the record's current version as a PDF (`503 pdf_unavailable` when no PDF service can render it). */
export async function exportPdf(kind: ShareKind, key: string, title: string): Promise<void> {
  const { blob, filename } = await download("/api/export/pdf", { query: { kind, key } });
  saveFile(blob, pdfName(filename, title));
}
