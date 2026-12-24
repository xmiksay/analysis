import { afterEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { mockApi } from "@/test/helpers";
import { pageView } from "@/test/content";
import { usePagesStore } from "./pages";
import { useSkillsStore } from "./skills";

/** A promise settled from outside, to order answers. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((res) => (resolve = res));
  return { promise, resolve };
}

const AT = "2026-12-03T12:00:00Z";
const skill = (name: string) => ({
  slug: "s",
  name,
  description: "D",
  body: "B",
  version_id: name,
  author: { label: "Ada" },
  created_at: AT,
  updated_at: AT,
});

describe("a restore and a load in flight", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("keeps the restored page when an older load answers later", async () => {
    setActivePinia(createPinia());
    const slow = deferred<{ body: unknown }>();
    mockApi({
      "GET /api/topics/t/overview/p": () => slow.promise,
      "POST /api/topics/t/overview/p/versions/v1/restore": { body: { ...pageView("t", "p", { body: "restored" }), warnings: [] } },
    });
    const store = usePagesStore();
    const r = { topic: "t", page: "p" };
    const loading = store.load(r);
    expect(await store.versions(r).restore("v1")).toEqual([]);
    slow.resolve({ body: pageView("t", "p", { body: "before" }) });
    await loading;
    expect(store.current?.body).toBe("restored");
  });

  it("keeps the restored skill when an older load answers later", async () => {
    setActivePinia(createPinia());
    const slow = deferred<{ body: unknown }>();
    mockApi({
      "GET /api/skills/s": () => slow.promise,
      "POST /api/skills/s/versions/v1/restore": { body: skill("restored") },
    });
    const store = useSkillsStore();
    const loading = store.loadDetail("s");
    await store.versions("s").restore("v1");
    slow.resolve({ body: skill("before") });
    await loading;
    expect(store.detail?.name).toBe("restored");
  });
});
