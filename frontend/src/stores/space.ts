import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type {
  Accepted,
  CreatedFeedToken,
  FeedTokenInfo,
  InvitationInfo,
  MemberInfo,
  Role,
  SpaceInput,
  TokenInfo,
} from "@/api/types";
import type { Patch } from "@/forms/patch";
import { useContextStore } from "./context";

/** Server state of the current space host: members, pending invitations, API and feed tokens. */
export const useSpaceStore = defineStore("space", () => {
  const members = ref<MemberInfo[]>([]);
  const invitations = ref<InvitationInfo[]>([]);
  const tokens = ref<TokenInfo[]>([]);
  const feedTokens = ref<FeedTokenInfo[]>([]);

  async function loadMembers(): Promise<void> {
    members.value = await get("/api/members");
  }

  async function setRole(userId: string, role: Role): Promise<void> {
    const updated = await send("put", "/api/members/{user_id}", { params: { user_id: userId }, body: { role } });
    members.value = members.value.map((m) => (m.user_id === userId ? updated : m));
  }

  async function removeMember(userId: string): Promise<void> {
    await send("delete", "/api/members/{user_id}", { params: { user_id: userId } });
    members.value = members.value.filter((m) => m.user_id !== userId);
  }

  async function loadInvitations(): Promise<void> {
    invitations.value = await get("/api/invitations");
  }

  /** Returns the accept link, which the server shows only once. */
  async function invite(email: string, role: Role): Promise<string> {
    const created = await send("post", "/api/invitations", { body: { email, role } });
    invitations.value = [created.invitation, ...invitations.value];
    return created.url;
  }

  async function revokeInvitation(id: string): Promise<void> {
    await send("delete", "/api/invitations/{id}", { params: { id } });
    invitations.value = invitations.value.filter((i) => i.id !== id);
  }

  /** Accepts an invitation to this space, then reloads the context so the member UI appears. */
  async function accept(token: string): Promise<Accepted> {
    const accepted = await send("post", "/api/invitations/{token}/accept", { params: { token } });
    await useContextStore().load();
    return accepted;
  }

  async function loadTokens(): Promise<void> {
    tokens.value = await get("/api/tokens");
  }

  /** Returns the secret, which the server shows only once. */
  async function createToken(name: string, role: Role): Promise<string> {
    const created = await send("post", "/api/tokens", { body: { name, role } });
    tokens.value = [created.token, ...tokens.value];
    return created.secret;
  }

  async function revokeToken(id: string): Promise<void> {
    await send("delete", "/api/tokens/{id}", { params: { id } });
    tokens.value = tokens.value.filter((t) => t.id !== id);
  }

  /** Your own feed tokens; an admin's: everyone's. */
  async function loadFeedTokens(): Promise<void> {
    feedTokens.value = await get("/api/feed-tokens");
  }

  /** Returns the secret and the feed URLs, which the server shows only once. */
  async function createFeedToken(name: string): Promise<CreatedFeedToken> {
    const created = await send("post", "/api/feed-tokens", { body: { name } });
    feedTokens.value = [created.token, ...feedTokens.value];
    return created;
  }

  async function revokeFeedToken(id: string): Promise<void> {
    await send("delete", "/api/feed-tokens/{id}", { params: { id } });
    feedTokens.value = feedTokens.value.filter((t) => t.id !== id);
  }

  /** A merge write of the space (name, MCP switches); the context follows. */
  async function update(body: Patch<SpaceInput>): Promise<void> {
    useContextStore().setSpace(await send("put", "/api/space", { body }));
  }

  const rename = (name: string) => update({ name });

  /** `slug` must repeat the space's slug (the server's confirmation). */
  async function deleteSpace(slug: string): Promise<void> {
    await send("delete", "/api/space", { body: { slug } });
  }

  return {
    members,
    invitations,
    tokens,
    feedTokens,
    loadMembers,
    setRole,
    removeMember,
    loadInvitations,
    invite,
    revokeInvitation,
    accept,
    loadTokens,
    createToken,
    revokeToken,
    loadFeedTokens,
    createFeedToken,
    revokeFeedToken,
    update,
    rename,
    deleteSpace,
  };
});
