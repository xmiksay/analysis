import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendForm, sendStatus } from "@/api/client";
import type {
  AttachmentInput,
  AttachmentSaved,
  AttachmentSummary,
  AttachmentsQuery,
  AttachmentView,
  FromUrlInput,
} from "@/api/types";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

/** What an upload sends besides the file (`tags`: one part per slug). */
export type UploadFields = { title?: string; description?: string; tags?: readonly string[] };

/** A written attachment and whether it is new (`201`) or the space's existing one of these bytes (`200`). */
export type AttachmentResult = { saved: AttachmentSaved; created: boolean };

/** A full attachment as a list row (tag objects → slugs, no description or markdown). */
export function toSummary(v: AttachmentView): AttachmentSummary {
  const { id, title, filename, content_type, size, source, extract_status, file_deleted_at, created_at, updated_at } = v;
  return { id, title, filename, content_type, size, source, extract_status, file_deleted_at, created_at, updated_at, tags: v.tags.map((t) => t.slug) };
}

/** The multipart body of `POST /api/attachments`; blank optional fields are left out (the server's defaults). */
export function uploadForm(file: File, fields: UploadFields = {}): FormData {
  const form = new FormData();
  form.append("file", file, file.name);
  if (fields.title?.trim()) form.append("title", fields.title.trim());
  if (fields.description?.trim()) form.append("description", fields.description);
  for (const tag of fields.tags ?? []) form.append("tags", tag);
  return form;
}

/** The attachments list ("load more"), the open attachment and the writes (docs/api/attachments.md). */
export const useAttachmentsStore = defineStore("attachments", () => {
  const list = pagedList((query: AttachmentsQuery) => get("/api/attachments", { query }), (a) => a.id);
  const detail = ref<AttachmentView | null>(null);
  const latest = latestOnly();

  async function loadDetail(id: string): Promise<void> {
    if (detail.value?.id !== id) detail.value = null;
    await latest(get("/api/attachments/{id}", { params: { id } }), (a) => (detail.value = a));
  }

  /** A written attachment replaces its loaded list row and the open detail. */
  function apply(view: AttachmentView): void {
    list.items.value = list.items.value.map((a) => (a.id === view.id ? toSummary(view) : a));
    if (detail.value?.id === view.id) detail.value = view;
  }

  /** A new attachment heads the loaded list (newest first); an existing one is replaced in place. */
  function applyCreated({ saved, created }: AttachmentResult): AttachmentResult {
    if (created && !list.items.value.some((a) => a.id === saved.id)) {
      list.items.value = [toSummary(saved), ...list.items.value];
      list.total.value += 1;
    } else {
      apply(saved);
    }
    return { saved, created };
  }

  /** `signal` aborts the upload (an `ApiError` of code `aborted`). */
  async function upload(file: File, fields: UploadFields = {}, signal?: AbortSignal): Promise<AttachmentResult> {
    const { status, body } = await sendForm("/api/attachments", uploadForm(file, fields), signal);
    return applyCreated({ saved: body, created: status === 201 });
  }

  /** The server downloads `url`; answers like an upload. */
  async function fromUrl(body: FromUrlInput): Promise<AttachmentResult> {
    const { status, body: saved } = await sendStatus("post", "/api/attachments/from-url", { body });
    return applyCreated({ saved, created: status === 201 });
  }

  /** A merge of the metadata (`null` clears a field). */
  async function update(id: string, body: Patch<AttachmentInput>): Promise<AttachmentSaved> {
    const saved = await send("put", "/api/attachments/{id}", { params: { id }, body });
    apply(saved);
    return saved;
  }

  /** A PDF's extraction runs again (`pending`; the markdown stays until it ends). */
  async function extract(id: string): Promise<void> {
    apply(await send("post", "/api/attachments/{id}/extract", { params: { id } }));
  }

  /** "Keep only the markdown": the file is gone for good. */
  async function dropFile(id: string): Promise<void> {
    apply(await send("delete", "/api/attachments/{id}/file", { params: { id } }));
  }

  async function remove(id: string): Promise<void> {
    await send("delete", "/api/attachments/{id}", { params: { id } });
    list.items.value = list.items.value.filter((a) => a.id !== id);
    list.total.value = Math.max(0, list.total.value - 1);
    if (detail.value?.id === id) detail.value = null;
  }

  /** One page of matches for a picker; kept out of the list state (the list page keeps its own filter). */
  async function find(q: string): Promise<AttachmentSummary[]> {
    return (await get("/api/attachments", { query: { q, limit: 20 } })).items;
  }

  return { ...list, detail, loadDetail, upload, fromUrl, update, extract, dropFile, remove, find };
});
