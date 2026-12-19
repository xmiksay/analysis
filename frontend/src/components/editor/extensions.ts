import type { AnyExtension } from "@tiptap/core";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { TableKit } from "@tiptap/extension-table";
import { Markdown } from "@tiptap/markdown";
import StarterKit from "@tiptap/starter-kit";
import { Marked, type marked } from "marked";
import { isAllowedUrl } from "@/markdown/render";
import { MarkdownImage } from "./image";

/** A link target the editor accepts: the reading renderer's allow-list (http(s), mailto, app paths). */
export function isEditorLink(url: string): boolean {
  const u = url.trim();
  return u !== "" && !/\s/.test(u) && isAllowedUrl(u);
}

/**
 * The toolbar's chart and diagram blocks (docs/api/series.md → Chart blocks): fenced code blocks whose info string
 * the reader draws; tiptap's code block keeps it (`language`) both ways.
 */
export const BLOCK_TEMPLATES = {
  chart: "series: series-slug\nfrom: -1y\nbucket: auto\ntitle: Title",
  mermaid: "graph TD\n  A[Start] --> B[End]",
} as const;

/**
 * The parser of the editor's markdown, its own instance (tiptap would otherwise configure the global one). Raw
 * HTML is no markup here, as in the reading renderer (`html: false`): without its block / inline HTML rules,
 * `<div>` or `<b>` stays literal text instead of being parsed into the schema or dropped.
 */
function markdownParser(): typeof marked {
  const parser = new Marked({ tokenizer: { html: () => undefined, tag: () => undefined } });
  // The option is typed as the global `marked`; tiptap uses only what an instance has too (Lexer, defaults, use).
  return parser as unknown as typeof marked;
}

/**
 * The editor's schema: the small markdown subset the texts keep to (docs/plan.md → UI), and images as
 * round-tripping chips (no picker: texts link them). No underline (markdown has none). Links obey the reading
 * renderer's allow-list, so the editor never stores a link the reader would drop.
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
    MarkdownImage,
    Markdown.configure({ marked: markdownParser() }),
  ];
}
