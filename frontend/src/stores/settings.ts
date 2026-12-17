import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { AccessPolicy, SpaceSettings } from "@/api/types";
import { useContextStore } from "./context";

/** Owner-only space settings: the space's own identity provider, mail server and access policy. */
export const useSettingsStore = defineStore("settings", () => {
  const settings = ref<SpaceSettings | null>(null);

  async function load(): Promise<void> {
    settings.value = await get("/api/space/settings");
  }

  /** `clientSecret` is write-only: omitted, the server keeps the stored one. */
  async function saveOidc(issuer: string, clientId: string, clientSecret?: string): Promise<void> {
    settings.value = await send("put", "/api/space/settings/oidc", {
      body: { issuer, client_id: clientId, ...(clientSecret ? { client_secret: clientSecret } : {}) },
    });
  }

  /** `url` is write-only (it holds the SMTP password): omitted, the server keeps the stored one. */
  async function saveSmtp(from: string, url?: string): Promise<void> {
    settings.value = await send("put", "/api/space/settings/smtp", { body: { from, ...(url ? { url } : {}) } });
  }

  async function clearSmtp(): Promise<void> {
    await send("delete", "/api/space/settings/smtp");
    await load();
  }

  /** Sends a test e-mail to the caller's own address. */
  async function testSmtp(): Promise<void> {
    await send("post", "/api/space/settings/smtp/test");
  }

  async function saveAccess(access: AccessPolicy): Promise<void> {
    settings.value = await send("put", "/api/space/settings/access", { body: access });
    // The members and invitations pages follow whether the IdP now owns the roles.
    const context = useContextStore();
    if (context.space) context.setSpace({ ...context.space, managed_by_idp: access.mode === "idp" });
  }

  return { settings, load, saveOidc, saveSmtp, clearSmtp, testSmtp, saveAccess };
});
