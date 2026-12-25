import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { ConnectorKeyState } from "@/api/types";

/**
 * The space's API keys of the keyed series connectors (docs/api/series.md → Connectors). Write-only: the list says
 * whether each provider has a key (admins also its last 4 characters, when and by whom); admins set and delete them.
 */
export const useConnectorKeysStore = defineStore("connectorKeys", () => {
  const keys = ref<ConnectorKeyState[]>([]);

  async function load(): Promise<void> {
    keys.value = await get("/api/space/connector-keys");
  }

  /** Stores (or replaces) the key; how many series that had failed for it are now due. */
  async function save(provider: string, key: string): Promise<number> {
    const saved = await send("put", "/api/space/connector-keys/{provider}", { params: { provider }, body: { key } });
    keys.value = keys.value.map((k) => (k.provider === provider ? saved.key : k));
    return saved.series_due;
  }

  async function remove(provider: string): Promise<void> {
    await send("delete", "/api/space/connector-keys/{provider}", { params: { provider } });
    const unset = { provider, set: false, last4: null, set_at: null, set_by: null };
    keys.value = keys.value.map((k) => (k.provider === provider ? unset : k));
  }

  return { keys, load, save, remove };
});
