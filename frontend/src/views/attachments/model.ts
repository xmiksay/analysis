import type { AttachmentView } from "@/api/types";

/** The `content_type` prefixes the list filters by (detected from the bytes). */
export const CONTENT_TYPE_FILTERS = [
  { value: "application/pdf", key: "pdf" },
  { value: "image/", key: "image" },
  { value: "text/", key: "text" },
] as const;

export const ATTACHMENT_FILTERS = ["q", "tag", "content_type"] as const;

export type EditModel = { title: string; description: string; tags: string[] };

export const toEditModel = (a: AttachmentView): EditModel => ({
  title: a.title,
  description: a.description,
  tags: a.tags.map((t) => t.slug),
});

/** The actions an attachment allows (the server's 409 rules, docs/api/attachments.md → Routes). */
export function actionsOf(a: AttachmentView) {
  const hasFile = !a.file_deleted_at;
  return {
    hasFile,
    extract: hasFile && a.content_type === "application/pdf",
    dropFile: hasFile && a.extract_status === "ok",
  };
}
