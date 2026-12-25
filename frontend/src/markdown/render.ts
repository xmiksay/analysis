import MarkdownIt, { type Token } from "markdown-it";
import type { CrossLink, LinkedNews } from "@/api/types";
import { crossLinkKey } from "@/content/links";

/**
 * Stored markdown is safe by construction at ingest, but the renderer is the last line (docs/api/ingest.md →
 * Rendering stored markdown): raw HTML off, links restricted, no math. markdown-it's default preset brings GFM
 * tables and strikethrough.
 */
const md = new MarkdownIt({ html: false, linkify: true, typographer: false });

/** A path of this app (`/…`), never a protocol-relative URL (`//host`, or `/\host`, which browsers read alike). */
export function isAppPath(url: string): boolean {
  return url.startsWith("/") && !/^\/[/\\]/.test(url);
}

/** An app path the SPA router owns: everything but the API (`/api/media/…` is a real resource). */
export function isRouterPath(url: string): boolean {
  return isAppPath(url) && !/^\/api(?:[/?#]|$)/i.test(url);
}

/** The link allow-list: http(s), mailto and app paths. A link failing it stays plain text. */
export function isAllowedUrl(url: string): boolean {
  return /^(?:https?:|mailto:)/i.test(url) || isAppPath(url);
}

md.validateLink = isAllowedUrl;

const isExternal = (href: string) => /^https?:/i.test(href);
/**
 * The app's own image proxy: a news article's images. Exactly the keys the server writes (`media::key`: 16
 * lowercase hex digits, an image extension kept), so no `..`, escape, query or fragment reaches another resource.
 */
const MEDIA = /^\/api\/media\/[0-9a-f]{16}(?:\.(?:png|jpg|jpeg|gif|webp|avif))?$/;
const isMedia = (src: string) => MEDIA.test(src);

/** A figure of the attachment `id`'s extracted markdown: exactly `/api/attachments/{id}/figures/{sha256}` as written. */
function isFigureOf(src: string, id: string): boolean {
  const prefix = `/api/attachments/${id}/figures/`;
  return src.startsWith(prefix) && /^[0-9a-f]{64}$/.test(src.slice(prefix.length));
}

/**
 * An image of the followed space `space`'s shared text, as the server rewrote it (docs/api/spaces.md → A shared
 * text): `/api/shared/{space}/figures/{id}/{sha256}` or `/api/shared/{space}/media/{key}`.
 */
function isSharedImage(src: string, space: string): boolean {
  const prefix = `/api/shared/${space}/`;
  if (!src.startsWith(prefix)) return false;
  const rest = src.slice(prefix.length);
  return /^figures\/[0-9a-f-]{36}\/[0-9a-f]{64}$/.test(rest) || MEDIA.test(`/api/${rest}`);
}

export interface RenderOptions {
  /** External URLs of the text that are stored news items: they link to the item, the original beside it. */
  linkedNews?: readonly LinkedNews[];
  /** Label of the link to the original URL of such a news item. */
  originalLabel?: string;
  /** Show `/api/media/…` images as images (a news article's text); elsewhere every image is a link. */
  images?: boolean;
  /**
   * The attachment whose extracted markdown this is (its own detail, or a PDF article's `article_attachment`):
   * its figures `/api/attachments/{id}/figures/{sha256}` show as images. Any other attachment's figure stays a link.
   */
  figures?: string | null;
  /** The followed space whose shared text this is: its `/api/shared/{space}/…` images show as images. */
  shared?: string | null;
  /** The text's cross-space links (`/@{space}/…`): an unavailable one is muted text, not a link. */
  crossLinks?: readonly CrossLink[];
  /** The tooltip of an unavailable cross-space link. */
  unavailableLabel?: string;
}

/**
 * What a link's closing tag needs: the external icon, the original URL of a linked news item; `unavailable`: a
 * cross-space link the reader may not open, rendered as a `span`.
 */
type LinkMeta = { external: boolean; original?: string; unavailable?: boolean };

interface Ctx {
  news: Map<string, string>;
  originalLabel: string;
  images: boolean;
  figures: string | null;
  shared: string | null;
  /** Normalized paths of the unavailable cross-space links. */
  unavailable: Set<string>;
  unavailableLabel: string;
}

const EXT_ICON = '<span class="md-ext" aria-hidden="true">↗</span>';
const EXT_REL = "noopener noreferrer nofollow";

/** Sets the link attributes of `href` on `tok` and returns what its closing tag needs. */
function decorateLink(tok: Token, href: string, ctx: Ctx): LinkMeta {
  if (ctx.unavailable.size && ctx.unavailable.has(crossLinkKey(href))) {
    tok.tag = "span";
    tok.attrs = null;
    tok.attrSet("class", "md-unavailable");
    tok.attrSet("title", ctx.unavailableLabel);
    tok.attrSet("data-test", "unavailable");
    return { external: false, unavailable: true };
  }
  const newsId = ctx.news.get(href);
  if (newsId) {
    tok.attrSet("href", `/news/${newsId}`);
    tok.attrSet("data-internal", "");
    return { external: false, original: href };
  }
  tok.attrSet("href", href);
  if (isRouterPath(href)) {
    tok.attrSet("data-internal", "");
    return { external: false };
  }
  if (isExternal(href)) {
    tok.attrSet("target", "_blank");
    tok.attrSet("rel", EXT_REL);
    return { external: true };
  }
  return { external: false };
}

function decorate(tokens: Token[], ctx: Ctx): void {
  for (const block of tokens) {
    const open: Token[] = [];
    for (const tok of block.children ?? []) {
      if (tok.type === "link_open") {
        tok.meta = decorateLink(tok, String(tok.attrGet("href") ?? ""), ctx);
        open.push(tok);
      } else if (tok.type === "link_close") {
        tok.meta = open.pop()?.meta ?? null;
      } else if (tok.type === "image") {
        const src = String(tok.attrGet("src") ?? "");
        if (
          (ctx.images && isMedia(src)) ||
          (ctx.figures && isFigureOf(src, ctx.figures)) ||
          (ctx.shared && isSharedImage(src, ctx.shared))
        ) {
          tok.attrSet("loading", "lazy");
          tok.attrSet("referrerpolicy", "no-referrer");
        } else if (open.length) {
          // Inside a link an image link would nest <a> elements: only its alt text stays.
          tok.type = "image_text";
          tok.attrs = null;
        } else {
          // Any other image is a link labelled by its alt text.
          tok.type = "image_link";
          tok.attrs = null;
          tok.meta = decorateLink(tok, src, ctx);
        }
      }
    }
  }
}

function closing(meta: LinkMeta | null, ctx: Ctx): string {
  const icon = meta?.external ? EXT_ICON : "";
  const original = meta?.original
    ? ` <a href="${md.utils.escapeHtml(meta.original)}" target="_blank" rel="${EXT_REL}" class="md-original">` +
      `${md.utils.escapeHtml(ctx.originalLabel)}${EXT_ICON}</a>`
    : "";
  // The tooltip alone is not announced reliably: screen readers get the label as visually hidden text.
  if (meta?.unavailable) return `<span class="sr-only"> (${md.utils.escapeHtml(ctx.unavailableLabel)})</span></span>`;
  return `${icon}</a>${original}`;
}

const ctxOf = (env: unknown) => (env as { ctx: Ctx }).ctx;

md.renderer.rules.link_close = (tokens, idx, _opts, env) => closing(tokens[idx]?.meta as LinkMeta | null, ctxOf(env));

md.renderer.rules.image_link = (tokens, idx, opts, env, self) => {
  const tok = tokens[idx]!;
  const alt = self.renderInlineAsText(tok.children ?? [], opts, env) || String(tok.attrGet("href"));
  const tag = (tok.meta as LinkMeta).unavailable ? "span" : "a";
  return `<${tag}${self.renderAttrs(tok)}>${md.utils.escapeHtml(alt)}${closing(tok.meta as LinkMeta, ctxOf(env))}`;
};

md.renderer.rules.image_text = (tokens, idx, opts, env, self) =>
  md.utils.escapeHtml(self.renderInlineAsText(tokens[idx]!.children ?? [], opts, env));

/** The block a fence's info string names (its first word, exactly as the server's `RenderKind::of_info`). */
export function renderKindOf(info: string): "chart" | "mermaid" | null {
  const word = info.trim().split(/\s+/)[0];
  return word === "chart" || word === "mermaid" ? word : null;
}

/**
 * A table in its own scroll box (`.md-table`, style.css): a wide one scrolls there, never the page. `relative`
 * holds the box's absolutely positioned descendants (`sr-only` text), which would escape it and widen the page.
 */
md.renderer.rules.table_open = (tokens, idx, opts, _env, self) => `<div class="md-table">${self.renderToken(tokens, idx, opts)}`;
md.renderer.rules.table_close = (tokens, idx, opts, _env, self) => `${self.renderToken(tokens, idx, opts)}</div>\n`;

/**
 * A ```` ```chart ```` / ```` ```mermaid ```` fence becomes a placeholder holding its source as a hidden code
 * block: `Markdown.vue` fills it with the server's SVG after render (`hydrateBlocks`), raw HTML staying off.
 */
const fence = md.renderer.rules.fence!;
md.renderer.rules.fence = (tokens, idx, opts, env, self) => {
  const tok = tokens[idx]!;
  const kind = renderKindOf(tok.info);
  if (!kind) return fence(tokens, idx, opts, env, self);
  return `<div class="md-render not-prose" data-render="${kind}"><pre hidden><code>${md.utils.escapeHtml(tok.content)}</code></pre></div>\n`;
};

/** Markdown → HTML for `v-html`. */
export function renderMarkdown(source: string, options: RenderOptions = {}): string {
  const news = new Map<string, string>();
  for (const n of options.linkedNews ?? []) {
    news.set(n.url, n.id);
    news.set(md.normalizeLink(n.url), n.id);
  }
  const unavailable = new Set((options.crossLinks ?? []).filter((l) => !l.available).map((l) => crossLinkKey(l.path)));
  const env = {
    ctx: {
      news,
      originalLabel: options.originalLabel ?? "original",
      images: options.images ?? false,
      figures: options.figures ?? null,
      shared: options.shared ?? null,
      unavailable,
      unavailableLabel: options.unavailableLabel ?? "unavailable",
    },
  };
  const tokens = md.parse(source, env);
  decorate(tokens, env.ctx);
  return md.renderer.render(tokens, md.options, env);
}

/** A search snippet: markdown shown as text, the server's `<b>…</b>` match marks kept as `<mark>`. */
export function snippetHtml(snippet: string): string {
  return md.utils.escapeHtml(snippet).replace(/&lt;b&gt;/g, "<mark>").replace(/&lt;\/b&gt;/g, "</mark>");
}
