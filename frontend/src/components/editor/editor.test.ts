import { afterEach, describe, expect, it, vi } from "vitest";
import { Editor } from "@tiptap/core";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import { defineComponent, h, ref } from "vue";
import { i18n, setLocale } from "@/i18n";
import { createAppRouter } from "@/router";
import { editorExtensions, isEditorLink } from "./extensions";
import MarkdownEditor from "./MarkdownEditor.vue";
import WysiwygEditor from "./WysiwygEditor.vue";

/** The subset the texts keep to, in the form tiptap writes it back (so it round-trips unchanged). */
const SAMPLE = `# Title

Some **bold** and *italic* text with \`code\`, a [link](https://x.cz/a) and an [app link](/analyses/a).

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

const headless = (markdown: string) =>
  new Editor({ extensions: editorExtensions(), content: markdown, contentType: "markdown" });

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
      "heading",
      "bulletList",
      "orderedList",
      "blockquote",
      "codeBlock",
      "table",
      "taskList",
    ]);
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
