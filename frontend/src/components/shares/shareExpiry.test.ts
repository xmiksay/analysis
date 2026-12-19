import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount } from "@vue/test-utils";
import { nextTick } from "vue";
import { i18n, setLocale } from "@/i18n";
import ShareExpiry from "./ShareExpiry.vue";

describe("share expiry", () => {
  beforeEach(() => {
    setLocale("en");
    vi.useFakeTimers({ now: new Date(2026, 11, 19, 23, 59, 30) });
  });
  afterEach(() => vi.useRealTimers());

  it("turns into 'expired' once the time passes, without a reload", async () => {
    const share = { expires_at: new Date(2026, 11, 19, 23, 59, 59).toISOString() };
    const wrapper = mount(ShareExpiry, { props: { share }, global: { plugins: [i18n] } });
    // Shown as the chosen day (minute precision), not as the next midnight.
    expect(wrapper.find("[data-test=expires]").text()).toBe("Dec 19, 2026, 11:59 PM");
    vi.advanceTimersByTime(60_000);
    await nextTick();
    expect(wrapper.find("[data-test=expired]").text()).toBe("expired");
    wrapper.unmount();
  });
});
