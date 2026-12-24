import { expect, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import type { Router } from "vue-router";

// Helpers for the edit forms' tests.

/** Types `text` as the raw markdown of the editor in the field `name`. */
export async function setMarkdown(wrapper: VueWrapper, name: string, text: string): Promise<void> {
  const field = wrapper.find(`[data-test=field-${name}]`);
  await field.find("[data-test=tab-raw]").trigger("click");
  await field.find("[data-test=raw]").setValue(text);
}

/** Submits the form `name` and waits for the requests and the navigation. */
export async function submit(wrapper: VueWrapper, name: string): Promise<void> {
  await wrapper.find(`[data-test=${name}]`).trigger("submit");
  await flushPromises();
}

/** Opens the confirm dialog inside `selector` and answers yes. */
export async function confirmIn(wrapper: VueWrapper, selector: string): Promise<void> {
  await wrapper.find(`${selector} [data-test=confirm-open]`).trigger("click");
  await wrapper.find(`${selector} [data-test=confirm-yes]`).trigger("click");
  await flushPromises();
}

/** The error shown next to the field `name` ("" without one). */
export function fieldError(wrapper: VueWrapper, name: string): string {
  const e = wrapper.find(`[data-test="field-${name}"] [data-test=field-error]`);
  return e.exists() ? e.text() : "";
}

/**
 * How long a lazy route chunk may take: its first import is transformed on demand, which under a loaded machine (a
 * cargo build alongside) took past `vi.waitFor`'s default 1 s.
 */
export const LAZY_ROUTE_MS = 15_000;

/** Waits until the router lands on `path` (lazy route chunks load in real time), then for its requests. */
export async function arrive(router: Router, path: string): Promise<void> {
  await vi.waitFor(() => expect(router.currentRoute.value.path).toBe(path), { timeout: LAZY_ROUTE_MS });
  await flushPromises();
}
