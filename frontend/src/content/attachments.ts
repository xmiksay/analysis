/** docs/api/attachments.md: a file is at most 50 MiB (checked here before the bytes are sent). */
export const MAX_FILE_BYTES = 50 * 1024 * 1024;

/** Bytes as B / KiB / MiB, in the locale's number format. */
export function formatSize(bytes: number, locale: string): string {
  const units = ["B", "KiB", "MiB", "GiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString(locale, { maximumFractionDigits: digits })} ${units[unit]}`;
}

/** The app path of an attachment: the internal link the texts use (docs/api/domain.md → Links). */
export const attachmentPath = (id: string) => `/attachments/${id}`;

/** The download URL of the original file. */
export const fileUrl = (id: string) => `/api/attachments/${id}/file`;

/**
 * The label of a markdown link to an attachment, read back as exactly the title's text: one line (a blank line would
 * end the paragraph) and every ASCII punctuation backslash-escaped (CommonMark allows it for all of them), so no
 * bracket, backtick code span, `<…>` autolink, emphasis or entity can end or reshape it.
 */
export const linkLabel = (title: string, id: string) =>
  title.replace(/\s+/g, " ").trim().replace(/[!-/:-@[-`{-~]/g, "\\$&") || id;

/** A markdown link to an attachment. */
export const attachmentLink = (title: string, id: string) => `[${linkLabel(title, id)}](${attachmentPath(id)})`;
