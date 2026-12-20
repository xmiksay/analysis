import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { DirectoryEntry, FollowerView, GrantView, OfferView, SharingInput } from "@/api/types";
import { useContextStore } from "./context";
import { useFollowsStore } from "./follows";

/** Owner-only trust management (docs/api/spaces.md → Trust): visibility, grants given, offers, follows, followers. */
export const useSharingStore = defineStore("sharing", () => {
  const grants = ref<GrantView[]>([]);
  const offers = ref<OfferView[]>([]);
  const directory = ref<DirectoryEntry[]>([]);
  const followers = ref<FollowerView[]>([]);

  async function loadGrants(): Promise<void> {
    grants.value = (await get("/api/sharing/grants")).items;
  }
  async function loadFollowers(): Promise<void> {
    followers.value = (await get("/api/sharing/followers")).items;
  }
  /** What this space may follow: grants offered to it and the public directory; and what it follows. */
  async function loadAvailable(): Promise<void> {
    const [o, d] = await Promise.all([get("/api/sharing/offers"), get("/api/sharing/directory"), useFollowsStore().load(true)]);
    offers.value = o.items;
    directory.value = d.items;
  }

  async function load(): Promise<void> {
    await Promise.all([loadGrants(), loadFollowers(), loadAvailable()]);
  }

  /** The answer is the space as now set: the context follows it. */
  async function save(input: SharingInput): Promise<void> {
    useContextStore().setSpace(await send("put", "/api/sharing", { body: input }));
    // A turn to private ends the follows that had no grant.
    await loadFollowers();
  }

  async function grant(reader: string): Promise<void> {
    await send("post", "/api/sharing/grants", { body: { reader } });
    await loadGrants();
  }

  /** The reader's follow ends with it. */
  async function revoke(reader: string): Promise<void> {
    await send("delete", "/api/sharing/grants/{reader}", { params: { reader } });
    await Promise.all([loadGrants(), loadFollowers()]);
  }

  /** A refused follow (the offer revoked, the space gone private) reloads the lists too, keeping its own error. */
  async function follow(publisher: string): Promise<void> {
    try {
      await send("put", "/api/sharing/follows/{publisher}", { params: { publisher } });
    } catch (e) {
      await loadAvailable().catch(() => undefined);
      throw e;
    }
    await loadAvailable();
  }

  async function unfollow(publisher: string): Promise<void> {
    await send("delete", "/api/sharing/follows/{publisher}", { params: { publisher } });
    await loadAvailable();
  }

  return { grants, offers, directory, followers, load, save, grant, revoke, follow, unfollow };
});
