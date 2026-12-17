import type { SpaceSettings } from "@/api/types";

/** An owner's view of a configured space. */
export const SETTINGS: SpaceSettings = {
  oidc: {
    issuer: "https://idp.example.com",
    client_id: "analysis",
    client_secret_set: true,
    redirect_uri: "http://acme.analysis.localhost:5173/api/auth/callback",
  },
  smtp: { smtp_set: true, from: "Analysis <noreply@example.com>" },
  access: { mode: "invite_only", default_role: "viewer", allowed_email_domains: [] },
};
