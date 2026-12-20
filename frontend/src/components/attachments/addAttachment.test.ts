import { afterEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import { defineComponent, h } from "vue";
import { i18n, setLocale } from "@/i18n";
import { createAppRouter } from "@/router";
import { attachmentView } from "@/test/content";
import { calls, mockApi, type Reply } from "@/test/helpers";
import AddAttachment from "./AddAttachment.vue";

const saved = (id: string) => ({ status: 201, body: { ...attachmentView(id), warnings: [] } });

/** The form inside a record's `<form>` (as in the editor's picker); `outerSubmit` counts that form's submits. */
function mountInForm(compact = true) {
  setLocale("en");
  const outerSubmit = vi.fn();
  const done = vi.fn();
  const Host = defineComponent(() => () =>
    h("form", { onSubmit: (e: Event) => (e.preventDefault(), outerSubmit()) }, [h(AddAttachment, { compact, onDone: done })]),
  );
  const wrapper = mount(Host, {
    global: { plugins: [createPinia(), createAppRouter(createMemoryHistory(), "space"), i18n] },
    attachTo: document.body,
  });
  return { wrapper, outerSubmit, done };
}

async function pickFile(wrapper: VueWrapper, file = new File(["x"], "a.pdf")): Promise<void> {
  const input = wrapper.find<HTMLInputElement>("[data-test=file]");
  Object.defineProperty(input.element, "files", { value: [file], configurable: true });
  await input.trigger("change");
}

/** Dispatches an Enter keydown on `el`; true when something prevented its default (an implicit submit). */
function pressEnter(el: Element, init: KeyboardEventInit = {}): boolean {
  const event = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init });
  el.dispatchEvent(event);
  return event.defaultPrevented;
}

/** A drag event (jsdom has no DragEvent / DataTransfer) carrying `files`; `folders` marks entries as directories. */
function dragEvent(type: string, files: File[] = [], folders: boolean[] = []): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  const items = files.map((_, i) => ({ webkitGetAsEntry: () => ({ isDirectory: folders[i] ?? false }) }));
  Object.defineProperty(event, "dataTransfer", { value: { types: ["Files"], files, items, dropEffect: "copy" } });
  return event;
}

const fieldError = (wrapper: VueWrapper) => wrapper.find("[data-test=field-file] [data-test=field-error]");
const posts = (fn: ReturnType<typeof mockApi>) => calls(fn).filter((c) => c.startsWith("POST"));

describe("AddAttachment", () => {
  // Each mounted form listens on the window: none may outlive its test.
  enableAutoUnmount(afterEach);
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  describe("Enter", () => {
    it("on a radio button submits neither the enclosing form nor this one", async () => {
      const fn = mockApi({ "POST /api/attachments": saved("n1") });
      const { wrapper, outerSubmit } = mountInForm();
      await pickFile(wrapper);
      expect(pressEnter(wrapper.find("[data-test=mode-url]").element)).toBe(true);
      await flushPromises();
      expect(outerSubmit).not.toHaveBeenCalled();
      expect(posts(fn)).toEqual([]);
    });

    it("in a text input adds this form only", async () => {
      const fn = mockApi({ "POST /api/attachments": saved("n1") });
      const { wrapper, outerSubmit, done } = mountInForm();
      await pickFile(wrapper);
      expect(pressEnter(wrapper.find("[data-test=add-title]").element)).toBe(true);
      await flushPromises();
      expect(outerSubmit).not.toHaveBeenCalled();
      expect(posts(fn)).toEqual(["POST /api/attachments"]);
      expect(done).toHaveBeenCalledOnce();
    });

    it("confirming an IME composition does nothing", async () => {
      const fn = mockApi({});
      const { wrapper } = mountInForm();
      await pickFile(wrapper);
      expect(pressEnter(wrapper.find("[data-test=add-title]").element, { isComposing: true })).toBe(false);
      await flushPromises();
      expect(posts(fn)).toEqual([]);
    });

    it("keeps its own meaning in a textarea and on a button", () => {
      mockApi({});
      const { wrapper } = mountInForm(false);
      expect(pressEnter(wrapper.find("[data-test=description]").element)).toBe(false);
      expect(pressEnter(wrapper.find("[data-test=add-submit]").element)).toBe(false);
    });
  });

  it("offers only the accepted kinds in the file picker", () => {
    const { wrapper } = mountInForm();
    const accept = wrapper.find("[data-test=file]").attributes("accept")!.split(",");
    expect(accept).toEqual(expect.arrayContaining([".pdf", "text/plain", ".md", "text/html", ".htm", "image/png", "image/avif"]));
    expect(accept).not.toContain("application/zip");
  });

  it("sends once while busy (a document is processed while the request waits)", async () => {
    let answer: (r: Reply) => void = () => {};
    const fn = mockApi({ "POST /api/attachments": () => new Promise<Reply>((resolve) => (answer = resolve)) });
    const { wrapper, done } = mountInForm();
    await pickFile(wrapper);
    await wrapper.find("[data-test=add-submit]").trigger("click");
    expect(wrapper.find("[data-test=uploading]").text()).toBe("Uploading and processing… a document can take up to a minute.");
    expect(wrapper.find("[data-test=add-submit]").attributes("disabled")).toBeDefined();
    expect(wrapper.find("[data-test=mode-url]").attributes("disabled")).toBeDefined();
    // A disabled button ignores clicks, but Enter reaches the handler.
    pressEnter(wrapper.find("[data-test=add-title]").element);
    await flushPromises();
    expect(posts(fn)).toEqual(["POST /api/attachments"]);

    answer(saved("n1"));
    await flushPromises();
    expect(done).toHaveBeenCalledOnce();
    expect(wrapper.find("[data-test=uploading]").exists()).toBe(false);
  });

  it("aborts an upload in flight when it goes away, silently", async () => {
    let signal: AbortSignal | undefined;
    const fn = vi.fn((_url: string, init?: RequestInit) => {
      signal = init?.signal ?? undefined;
      return new Promise<Response>((_, reject) => signal?.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError"))));
    });
    vi.stubGlobal("fetch", fn);
    const { wrapper, done } = mountInForm();
    await pickFile(wrapper);
    await wrapper.find("[data-test=add-submit]").trigger("click");
    expect(signal?.aborted).toBe(false);
    wrapper.unmount();
    await flushPromises();
    expect(signal?.aborted).toBe(true);
    expect(done).not.toHaveBeenCalled();
  });

  describe("drag and drop", () => {
    it("takes one dropped file", async () => {
      mockApi({});
      const { wrapper } = mountInForm();
      wrapper.find("[data-test=dropzone]").element.dispatchEvent(dragEvent("drop", [new File(["x"], "r.pdf")]));
      await flushPromises();
      expect(wrapper.find("[data-test=picked]").text()).toContain("r.pdf");
    });

    it("refuses several files before sending anything", async () => {
      const fn = mockApi({ "POST /api/attachments": saved("n1") });
      const { wrapper } = mountInForm();
      const files = [new File(["x"], "a.pdf"), new File(["y"], "b.pdf")];
      wrapper.find("[data-test=dropzone]").element.dispatchEvent(dragEvent("drop", files));
      await flushPromises();
      expect(fieldError(wrapper).text()).toBe("Send one file at a time.");
      expect(wrapper.find("[data-test=picked]").exists()).toBe(false);
      expect(wrapper.find("[data-test=add-submit]").attributes("disabled")).toBeDefined();
      pressEnter(wrapper.find("[data-test=add-title]").element);
      await flushPromises();
      expect(posts(fn)).toEqual([]);
      // Picking one file clears it.
      await pickFile(wrapper);
      expect(fieldError(wrapper).exists()).toBe(false);
    });

    it("refuses a folder with a message of its own", async () => {
      const fn = mockApi({});
      const { wrapper } = mountInForm();
      wrapper.find("[data-test=dropzone]").element.dispatchEvent(dragEvent("drop", [new File([], "docs")], [true]));
      await flushPromises();
      expect(fieldError(wrapper).text()).toBe("A folder cannot be uploaded: drop a single file.");
      expect(wrapper.find("[data-test=picked]").exists()).toBe(false);
      expect(posts(fn)).toEqual([]);
    });

    it("stays highlighted while the drag moves over the zone's children", async () => {
      mockApi({});
      const { wrapper } = mountInForm();
      const zone = wrapper.find("[data-test=dropzone]");
      const child = zone.find("p").element;
      const highlighted = () => zone.classes().includes("border-blue-500");
      zone.element.dispatchEvent(dragEvent("dragenter"));
      child.dispatchEvent(dragEvent("dragenter"));
      child.dispatchEvent(dragEvent("dragleave"));
      await flushPromises();
      expect(highlighted()).toBe(true);
      zone.element.dispatchEvent(dragEvent("dragleave"));
      await flushPromises();
      expect(highlighted()).toBe(false);
    });

    it("keeps the browser from opening a file dropped outside the zone while it is open", () => {
      mockApi({});
      const { wrapper } = mountInForm();
      const outside = dragEvent("drop", [new File(["x"], "a.pdf")]);
      document.body.dispatchEvent(outside);
      expect(outside.defaultPrevented).toBe(true);
      const over = dragEvent("dragover", [new File(["x"], "a.pdf")]);
      document.body.dispatchEvent(over);
      expect(over.defaultPrevented).toBe(true);
      expect((over as unknown as DragEvent).dataTransfer!.dropEffect).toBe("none");

      wrapper.unmount();
      const after = dragEvent("drop", [new File(["x"], "a.pdf")]);
      document.body.dispatchEvent(after);
      expect(after.defaultPrevented).toBe(false);
    });
  });
});
