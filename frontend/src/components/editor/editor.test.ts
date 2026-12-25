import { afterEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { Editor, type JSONContent } from "@tiptap/core";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import { defineComponent, h, ref } from "vue";
import { i18n, setLocale } from "@/i18n";
import { attachmentSummary, attachmentView } from "@/test/content";
import { calls, mockApi } from "@/test/helpers";
import { createAppRouter } from "@/router";
import { BLOCK_TEMPLATES, editorExtensions, isEditorLink } from "./extensions";
import MarkdownEditor from "./MarkdownEditor.vue";
import WysiwygEditor from "./WysiwygEditor.vue";

/** The subset the texts keep to, in the form tiptap writes it back (so it round-trips unchanged). */
const SAMPLE = `# Title

Some **bold** and *italic* text with \`code\`, a [link](https://x.cz/a) and an [app link](/analyses/a).

An image ![a chart](/media/c.png) and ![](https://x.cz/p.png "Q3 *plan*"), and &lt;tag&gt; as text.

## Lists

- one
- two
  - nested

1. first
2. second

> a quote

\`\`\`
let x = 1;
\`\`\`

| a   | b   |
| --- | --- |
| 1   | 2   |

- [ ] todo
- [x] done`;

// Editors left alive keep prosemirror's selection timers running past the jsdom teardown,
// where they throw "document is not defined" as an unhandled error and fail the run.
enableAutoUnmount(afterEach);
const editors: Editor[] = [];
afterEach(() => editors.splice(0).forEach((ed) => ed.destroy()));

const headless = (markdown: string) => {
  const ed = new Editor({ extensions: editorExtensions(), content: markdown, contentType: "markdown" });
  editors.push(ed);
  return ed;
};

/** Blank-line runs are layout, not content: tiptap pads tables with an extra one. */
const squeeze = (md: string) => md.replace(/\n{3,}/g, "\n\n").trim();

describe("markdown conversion", () => {
  it("round-trips the markdown subset", () => {
    const out = headless(SAMPLE).getMarkdown();
    expect(squeeze(out)).toBe(squeeze(SAMPLE));
    // Stable: a second pass changes nothing.
    expect(headless(out).getMarkdown()).toBe(out);
  });

  it("parses every construct into its node", () => {
    const types = (headless(SAMPLE).getJSON().content ?? []).map((n) => n.type);
    expect(types).toEqual([
      "heading",
      "paragraph",
      "paragraph",
      "heading",
      "bulletList",
      "orderedList",
      "blockquote",
      "codeBlock",
      "table",
      "taskList",
    ]);
  });

  it("keeps images with their alt text, target and title", () => {
    const para: JSONContent | undefined = headless('![alt *x*](/i.png "T") ![](<a b.png>)').getJSON().content?.[0];
    expect(para?.content?.filter((n) => n.type === "image").map((n) => n.attrs)).toEqual([
      { src: "/i.png", alt: "alt *x*", title: "T" },
      { src: "a b.png", alt: "", title: null },
    ]);
    expect(headless('![alt *x*](/i.png "T") ![](<a b.png>)').getMarkdown()).toBe('![alt *x*](/i.png "T") ![](<a b.png>)');
  });

  it("keeps HTML-like text as literal text, never as markup", () => {
    const ed = headless("<div>x</div> and <b>y</b>\n\n<section>\nblock\n</section>");
    expect(ed.getText()).toContain("<div>x</div> and <b>y</b>");
    expect(ed.getText()).toContain("<section>");
    expect(ed.getJSON().content?.[0]?.content?.some((n) => n.marks?.length)).toBe(false);
    // Written back escaped, which the reader shows as the same literal text.
    expect(ed.getMarkdown()).toContain("&lt;div&gt;x&lt;/div&gt; and &lt;b&gt;y&lt;/b&gt;");
  });

  it("refuses to set a link off the allow-list", () => {
    const ed = headless("word");
    ed.commands.selectAll();
    expect(ed.commands.setLink({ href: "javascript:alert(1)" })).toBe(false);
    expect(ed.commands.setLink({ href: "//evil.example/x" })).toBe(false);
    expect(ed.getMarkdown()).toBe("word");
    expect(ed.commands.setLink({ href: "/topics/t" })).toBe(true);
    expect(ed.getMarkdown()).toBe("[word](/topics/t)");
  });
});

describe("isEditorLink", () => {
  it("allows what the renderer allows", () => {
    for (const ok of ["https://x.cz/a", "http://x.cz", "mailto:a@x.cz", "/analyses/a", "/topics/t/overview/p#s", " /news/1 "]) {
      expect(isEditorLink(ok), ok).toBe(true);
    }
    for (const bad of ["", "  ", "javascript:alert(1)", "//evil.example", "/\\evil.example", "ftp://x.cz", "x.cz/a", "https://x.cz/a b"]) {
      expect(isEditorLink(bad), bad).toBe(false);
    }
  });
});

function mountEditor(initial: string) {
  setLocale("en");
  const value = ref(initial);
  const Host = defineComponent(() => () =>
    h(MarkdownEditor, { modelValue: value.value, "onUpdate:modelValue": (v: string) => (value.value = v), label: "Body" }),
  );
  const wrapper = mount(Host, {
    global: { plugins: [createPinia(), createAppRouter(createMemoryHistory(), "space"), i18n] },
    attachTo: document.body,
  });
  return { wrapper, value };
}

describe("MarkdownEditor", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("opens on the WYSIWYG tab and syncs both ways when switching tabs", async () => {
    const { wrapper, value } = mountEditor("# Hello\n\nworld");
    await flushPromises();
    expect(wrapper.find("[data-test=tab-wysiwyg]").attributes("aria-selected")).toBe("true");
    expect(wrapper.find(".ProseMirror h1").text()).toBe("Hello");
    // Loading re-formats nothing into the model: no edit, no update.
    expect(value.value).toBe("# Hello\n\nworld");

    await wrapper.find("[data-test=tab-raw]").trigger("click");
    const raw = wrapper.find<HTMLTextAreaElement>("[data-test=raw]");
    expect(raw.element.value).toBe("# Hello\n\nworld");
    await raw.setValue("## Changed\n\n- a\n- b");
    expect(value.value).toBe("## Changed\n\n- a\n- b");

    await wrapper.find("[data-test=tab-preview]").trigger("click");
    expect(wrapper.find("[data-test=preview] h2").text()).toBe("Changed");

    await wrapper.find("[data-test=tab-wysiwyg]").trigger("click");
    await flushPromises();
    expect(wrapper.find(".ProseMirror h2").text()).toBe("Changed");
    expect(wrapper.findAll(".ProseMirror li")).toHaveLength(2);
  });

  it("emits the markdown of WYSIWYG edits", async () => {
    const { wrapper, value } = mountEditor("start");
    await flushPromises();
    const editor = wrapper.findComponent(WysiwygEditor).vm.editor!;
    editor.commands.selectAll();
    editor.commands.toggleBold();
    expect(value.value).toBe("**start**");
    await wrapper.find("[data-test=tb-bulletList]").trigger("click");
    expect(value.value).toBe("- **start**");
  });

  it("validates the link target it prompts for", async () => {
    const { wrapper, value } = mountEditor("word");
    await flushPromises();
    const editor = wrapper.findComponent(WysiwygEditor).vm.editor!;
    editor.commands.selectAll();

    vi.stubGlobal("prompt", vi.fn(() => "javascript:alert(1)"));
    await wrapper.find("[data-test=tb-link]").trigger("click");
    expect(wrapper.find("[data-test=link-error]").exists()).toBe(true);
    expect(value.value).toBe("word");

    vi.stubGlobal("prompt", vi.fn(() => "https://x.cz/a"));
    await wrapper.find("[data-test=tb-link]").trigger("click");
    expect(wrapper.find("[data-test=link-error]").exists()).toBe(false);
    expect(value.value).toBe("[word](https://x.cz/a)");
  });

  it("inserts a table", async () => {
    const { wrapper, value } = mountEditor("");
    await flushPromises();
    await wrapper.find("[data-test=tb-table]").trigger("click");
    expect(wrapper.find(".ProseMirror table").exists()).toBe(true);
    expect(value.value).toContain("| --- |");
  });
});

describe("chart and diagram blocks", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  const BLOCKS = "Text\n\n```chart\nseries: a, b\nfrom: -1y # last year\n```\n\n```mermaid\ngraph TD\n  A-->B\n```";

  it("round-trip as fenced code blocks with their info string", () => {
    const ed = headless(BLOCKS);
    expect(ed.getJSON().content?.filter((n) => n.type === "codeBlock").map((n) => n.attrs?.language)).toEqual(["chart", "mermaid"]);
    expect(ed.getMarkdown()).toBe(BLOCKS);
  });

  it("are inserted from the toolbar (after a code block the cursor is in) and drawn in the preview", async () => {
    mockApi({ "POST /api/render": { text: '<svg xmlns="http://www.w3.org/2000/svg"><title>T</title></svg>' } });
    const { wrapper, value } = mountEditor("");
    await flushPromises();
    await wrapper.find("[data-test=tb-chart]").trigger("click");
    expect(value.value).toBe(`\`\`\`chart\n${BLOCK_TEMPLATES.chart}\n\`\`\``);
    await wrapper.find("[data-test=tb-mermaid]").trigger("click");
    expect(value.value).toBe(`\`\`\`chart\n${BLOCK_TEMPLATES.chart}\n\`\`\`\n\n\`\`\`mermaid\n${BLOCK_TEMPLATES.mermaid}\n\`\`\``);

    await wrapper.find("[data-test=tab-preview]").trigger("click");
    await flushPromises();
    // The chart in both drawings (wide and narrow), the diagram once.
    expect(wrapper.findAll("[data-test=preview] [data-render] svg[role=img]")).toHaveLength(3);
    expect(wrapper.findAll("[data-test=preview] [data-render-status=ok]")).toHaveLength(2);
  });
});

describe("inserting an attachment link", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  const FOUND = { items: [attachmentSummary("a1", { title: "Q3 [draft]" })], total: 1 };

  it("searches the attachments and inserts the picked one at the raw cursor", async () => {
    const fn = mockApi({ "GET /api/attachments?limit=20": { body: FOUND }, "GET /api/attachments?q=rep&limit=20": { body: FOUND } });
    const { wrapper, value } = mountEditor("");
    await wrapper.find("[data-test=tab-raw]").trigger("click");
    const raw = wrapper.find<HTMLTextAreaElement>("[data-test=raw]");
    await raw.setValue("Hello world");
    raw.element.setSelectionRange(6, 6);

    await wrapper.find("[data-test=insert-attachment]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("GET /api/attachments?limit=20");
    await wrapper.find("[data-test=picker-q]").setValue("rep");
    await wrapper.find("[data-test=picker-q]").trigger("keydown", { key: "Enter" });
    await flushPromises();
    expect(calls(fn)).toContain("GET /api/attachments?q=rep&limit=20");
    await wrapper.find("[data-test=pick-a1]").trigger("click");
    await flushPromises();

    expect(value.value).toBe("Hello [Q3 \\[draft\\]](/attachments/a1)world");
    expect(wrapper.find("[data-test=attachment-picker]").exists()).toBe(false);
    // The reader renders it as an internal link with the title.
    await wrapper.find("[data-test=tab-preview]").trigger("click");
    const a = wrapper.find("[data-test=preview] a");
    expect(a.attributes("href")).toBe("/attachments/a1");
    expect(a.text()).toBe("Q3 [draft]");
  });

  it("uploads a new attachment inline and links it", async () => {
    mockApi({
      "GET /api/attachments?limit=20": { body: { items: [], total: 0 } },
      "POST /api/attachments": { status: 201, body: { ...attachmentView("n1", { title: "Fresh" }), warnings: [] } },
    });
    const { wrapper, value } = mountEditor("");
    await wrapper.find("[data-test=tab-raw]").trigger("click");
    await wrapper.find("[data-test=insert-attachment]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=picker-add]").trigger("click");
    // The compact form: a title, no description or tags.
    expect(wrapper.find("[data-test=description]").exists()).toBe(false);
    const input = wrapper.find<HTMLInputElement>("[data-test=file]");
    Object.defineProperty(input.element, "files", { value: [new File(["x"], "f.pdf")] });
    await input.trigger("change");
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(value.value).toBe("[Fresh](/attachments/n1)");
  });

  /** Focusing scrolls the selection into view, which measures a Range: jsdom has no layout. */
  function stubRangeLayout() {
    const proto = Range.prototype as unknown as Record<string, unknown>;
    proto.getClientRects = () => [];
    proto.getBoundingClientRect = () => ({ top: 0, bottom: 0, left: 0, right: 0, width: 0, height: 0 });
    onTestFinished(() => {
      delete proto.getClientRects;
      delete proto.getBoundingClientRect;
    });
  }

  it("is a dialog: the search box takes the focus, Escape closes it and the opener gets the focus back", async () => {
    mockApi({ "GET /api/attachments?limit=20": { body: FOUND } });
    const { wrapper } = mountEditor("");
    await wrapper.find("[data-test=tab-raw]").trigger("click");
    const opener = wrapper.find("[data-test=insert-attachment]");
    await opener.trigger("click");
    await flushPromises();
    const picker = wrapper.find("[data-test=attachment-picker]");
    expect(picker.attributes("role")).toBe("dialog");
    expect(picker.attributes("aria-label")).toBe("Attachment link");
    expect(document.activeElement).toBe(wrapper.find("[data-test=picker-q]").element);

    await wrapper.find("[data-test=picker-q]").trigger("keydown", { key: "Escape" });
    await flushPromises();
    expect(wrapper.find("[data-test=attachment-picker]").exists()).toBe(false);
    expect(document.activeElement).toBe(opener.element);
  });

  it("puts the link after a WYSIWYG code block, where it could only be literal text", async () => {
    stubRangeLayout();
    mockApi({ "GET /api/attachments?limit=20": { body: FOUND } });
    const { wrapper, value } = mountEditor("```\nlet x = 1;\n```");
    await flushPromises();
    wrapper.findComponent(WysiwygEditor).vm.editor!.commands.focus("end");
    await wrapper.find("[data-test=insert-attachment]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=pick-a1]").trigger("click");
    await flushPromises();
    expect(value.value).toBe("```\nlet x = 1;\n```\n\n[Q3 \\[draft\\]](/attachments/a1)");
  });

  it("inserts a link in the WYSIWYG editor", async () => {
    stubRangeLayout();
    mockApi({ "GET /api/attachments?limit=20": { body: FOUND } });
    const { wrapper, value } = mountEditor("Start");
    await flushPromises();
    wrapper.findComponent(WysiwygEditor).vm.editor!.commands.focus("end");
    await wrapper.find("[data-test=insert-attachment]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=pick-a1]").trigger("click");
    await flushPromises();
    expect(value.value).toBe("Start[Q3 \\[draft\\]](/attachments/a1)");
  });
});
