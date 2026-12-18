import type { AnyExtension } from "@tiptap/core";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { TableKit } from "@tiptap/extension-table";
import { Markdown } from "@tiptap/markdown";
import StarterKit from "@tiptap/starter-kit";
import { isAllowedUrl } from "@/markdown/render";

/** A link target the editor accepts: the reading renderer's allow-list (http(s), mailto, app paths). */
export function isEditorLink(url: string): boolean {
  const u = url.trim();
  return u !== "" && !/\s/.test(u) && isAllowedUrl(u);
}

/**
 * The editor's schema: the small markdown subset the texts keep to (docs/plan.md → UI). No images (texts link
 * them), no underline (markdown has none). Links obey the reading renderer's allow-list, so the editor never
 * stores a link the reader would drop.
 */
export function editorExtensions(): AnyExtension[] {
  return [
    StarterKit.configure({
      underline: false,
      link: {
        openOnClick: false,
        autolink: true,
        defaultProtocol: "https",
        isAllowedUri: (url) => isEditorLink(url),
        shouldAutoLink: (url) => /^https?:\/\//i.test(url),
      },
    }),
    TableKit.configure({ table: { resizable: false } }),
    TaskList,
    TaskItem.configure({ nested: true }),
    Markdown,
  ];
}
