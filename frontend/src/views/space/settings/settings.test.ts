import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { useContextStore } from "@/stores/context";
import { calls, mockApi, mountApp, pageCalls, spaceCtx, type Reply } from "@/test/helpers";
import { SETTINGS } from "@/test/settings";

vi.mock("@/navigate", () => ({ goTo: vi.fn() }));

/** Opens `/settings` as the owner on the given tab. */
async function openTab(tab: string, replies: Record<string, Reply | ((body: unknown) => Reply)> = {}) {
  const fn = mockApi({ "GET /api/space/settings": { body: SETTINGS }, ...replies });
  const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
  await wrapper.find(`[data-test=tab-${tab}]`).trigger("click");
  return { wrapper, fn, sent: () => JSON.parse(String(fn.mock.calls.at(-1)?.[1]?.body)) as unknown };
}

describe("settings: authentication", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the redirect URI to register with a copy button", async () => {
    const { wrapper } = await openTab("auth");
    expect(wrapper.find("[data-test=redirect-uri]").text()).toBe(SETTINGS.oidc.redirect_uri);
    expect(wrapper.find("[data-test=oidc-form]").text()).toContain("Register this redirect URI");
    expect(wrapper.find("[data-test=oidc-form]").text()).toContain("Copy");
  });

  it("keeps the secret write-only: not sent when left empty", async () => {
    const { wrapper, fn, sent } = await openTab("auth", {
      "PUT /api/space/settings/oidc": { body: SETTINGS },
    });
    expect(wrapper.find("[data-test=client-secret]").attributes("placeholder")).toBe("unchanged");
    expect((wrapper.find("[data-test=client-secret]").element as HTMLInputElement).value).toBe("");
    await wrapper.find("[data-test=client-id]").setValue("analysis-2");
    await wrapper.find("[data-test=oidc-form]").trigger("submit");
    await flushPromises();
    expect(calls(fn)).toContain("PUT /api/space/settings/oidc");
    expect(sent()).toEqual({ issuer: "https://idp.example.com", client_id: "analysis-2" });
    expect(wrapper.text()).toContain("Saved.");
  });

  it("sends a typed secret", async () => {
    const { wrapper, sent } = await openTab("auth", { "PUT /api/space/settings/oidc": { body: SETTINGS } });
    await wrapper.find("[data-test=client-secret]").setValue("s3cret");
    await wrapper.find("[data-test=oidc-form]").trigger("submit");
    await flushPromises();
    expect(sent()).toEqual({ issuer: "https://idp.example.com", client_id: "analysis", client_secret: "s3cret" });
  });

  it("warns before changing the issuer", async () => {
    const { wrapper } = await openTab("auth");
    expect(wrapper.find("[data-test=issuer-warning]").exists()).toBe(false);
    await wrapper.find("[data-test=issuer]").setValue("https://other.example.com");
    expect(wrapper.find("[data-test=issuer-warning]").text()).toContain("Changing the issuer");
  });

  it("reloads the context after changing the issuer: the own session ended", async () => {
    const { wrapper, fn } = await openTab("auth", {
      "PUT /api/space/settings/oidc": { body: SETTINGS },
      "GET /api/context": { body: { kind: "space" } },
    });
    const contextCalls = () => calls(fn).filter((c) => c === "GET /api/context").length;
    const before = contextCalls();
    await wrapper.find("[data-test=issuer]").setValue("https://other.example.com");
    await wrapper.find("[data-test=oidc-form]").trigger("submit");
    await flushPromises();
    expect(contextCalls()).toBe(before + 1);
  });

  it("explains a failed discovery", async () => {
    const { wrapper } = await openTab("auth", {
      "PUT /api/space/settings/oidc": { status: 422, body: { code: "oidc_discovery_failed" } },
    });
    await wrapper.find("[data-test=oidc-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe(
      "The identity provider did not answer discovery at this issuer.",
    );
  });
});

describe("settings: e-mail", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("saves the sender without re-sending the stored URL", async () => {
    const { wrapper, sent } = await openTab("email", { "PUT /api/space/settings/smtp": { body: SETTINGS } });
    expect(wrapper.find("[data-test=smtp-state]").text()).toBe("An SMTP server is set.");
    await wrapper.find("[data-test=smtp-from]").setValue("noreply@acme.example");
    await wrapper.find("[data-test=smtp-form]").trigger("submit");
    await flushPromises();
    expect(sent()).toEqual({ from: "noreply@acme.example" });
  });

  it("sends a test e-mail", async () => {
    const { wrapper, fn } = await openTab("email", { "POST /api/space/settings/smtp/test": { status: 204 } });
    await wrapper.find("[data-test=smtp-test]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("POST /api/space/settings/smtp/test");
    expect(wrapper.find("[data-test=notice]").text()).toBe("Test e-mail sent to your address.");
  });

  it("explains a failed test e-mail", async () => {
    const { wrapper } = await openTab("email", {
      "POST /api/space/settings/smtp/test": { status: 422, body: { code: "smtp_failed" } },
    });
    await wrapper.find("[data-test=smtp-test]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe("The e-mail could not be sent through the SMTP server.");
  });

  it("removes the SMTP server after confirmation", async () => {
    vi.stubGlobal("confirm", () => true);
    let removed = false;
    const { wrapper, fn } = await openTab("email", {
      // The reload after the deletion sees the cleared settings.
      "GET /api/space/settings": () => ({ body: removed ? { ...SETTINGS, smtp: { smtp_set: false } } : SETTINGS }),
      "DELETE /api/space/settings/smtp": () => {
        removed = true;
        return { status: 204 };
      },
    });
    await wrapper.find("[data-test=smtp-remove]").trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).toEqual(["GET /api/space/settings", "DELETE /api/space/settings/smtp", "GET /api/space/settings"]);
    expect(wrapper.find("[data-test=smtp-state]").text()).toContain("No SMTP server is set");
    expect(wrapper.find("[data-test=smtp-test]").exists()).toBe(false);
  });
});

describe("settings: access", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("saves an open policy with the domains split per line", async () => {
    const { wrapper, sent } = await openTab("access", {
      "PUT /api/space/settings/access": (body) => ({ body: { ...SETTINGS, access: body } }),
    });
    expect(wrapper.find("[data-test=open-options]").exists()).toBe(false);
    await wrapper.find("[data-test=mode-open]").setValue(true);
    await wrapper.find("[data-test=open-options] select").setValue("editor");
    await wrapper.find("[data-test=domains]").setValue(" example.com \n\nacme.example\n");
    await wrapper.find("[data-test=access-form]").trigger("submit");
    await flushPromises();
    expect(sent()).toEqual({
      mode: "open",
      default_role: "editor",
      allowed_email_domains: ["example.com", "acme.example"],
    });
    expect(wrapper.text()).toContain("Saved.");
  });

  it("switching to idp makes the members page read-only", async () => {
    const { wrapper } = await openTab("access", {
      "PUT /api/space/settings/access": (body) => ({ body: { ...SETTINGS, access: body } }),
    });
    expect(wrapper.text()).toContain("Roles come from the ID token");
    await wrapper.find("[data-test=mode-idp]").setValue(true);
    await wrapper.find("[data-test=access-form]").trigger("submit");
    await flushPromises();
    expect(useContextStore().managedByIdp).toBe(true);
  });

  it("explains invalid domains", async () => {
    const { wrapper } = await openTab("access", {
      "PUT /api/space/settings/access": {
        status: 422,
        body: { code: "validation", fields: { allowed_email_domains: "invalid" } },
      },
    });
    await wrapper.find("[data-test=access-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe("Enter valid domain names, one per line.");
  });
});
