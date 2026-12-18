import { Node } from "@tiptap/core";

type ImageAttrs = { src: string; alt: string; title: string | null };

/** A link target that markdown needs in `<…>`: whitespace or parentheses would end it early. */
const destination = (src: string) => (/[\s()<>]/.test(src) ? `<${src}>` : src);

/** `![alt](src "title")`, the form the texts use; `alt` is kept as written (it may hold inline markdown). */
export function imageMarkdown({ src, alt, title }: ImageAttrs): string {
  const t = title ? ` "${title.replace(/(["\\])/g, "\\$1")}"` : "";
  return `![${alt}](${destination(src)}${t})`;
}

/**
 * A markdown image, kept so that it round-trips. The editor shows a chip with the alt text and the target, never
 * the picture itself: loading it would hit any host the text names (the reading view decides what to show).
 */
export const MarkdownImage = Node.create({
  name: "image",
  inline: true,
  group: "inline",
  atom: true,
  draggable: true,
  selectable: true,

  addAttributes() {
    return { src: { default: "" }, alt: { default: "" }, title: { default: null } };
  },

  parseHTML() {
    return [
      {
        tag: "span[data-md-image]",
        getAttrs: (el) => ({
          src: el.getAttribute("data-src") ?? "",
          alt: el.getAttribute("data-alt") ?? "",
          title: el.getAttribute("data-title"),
        }),
      },
    ];
  },

  renderHTML({ node }) {
    const { src, alt, title } = node.attrs as ImageAttrs;
    return [
      "span",
      {
        "data-md-image": "",
        "data-src": src,
        "data-alt": alt,
        ...(title ? { "data-title": title } : {}),
        title: src,
        class: "rounded border border-slate-300 bg-slate-100 px-1 text-xs dark:border-slate-700 dark:bg-slate-800",
      },
      `🖼 ${alt || src}`,
    ];
  },

  markdownTokenName: "image",
  parseMarkdown: (token) => ({
    type: "image",
    attrs: { src: String(token.href ?? ""), alt: String(token.text ?? ""), title: token.title ? String(token.title) : null },
  }),
  renderMarkdown: (node) => imageMarkdown(node.attrs as ImageAttrs),
});
