import { describe, expect, it } from "vitest";
import type { SharedTopic } from "@/api/types";
import { crossLinkKey, sharedPath } from "./links";
import { sharedTopicRows } from "./tree";

const t = (slug: string, parent: string | null = null): SharedTopic => ({ slug, parent, title: slug.toUpperCase(), position: 0 });

describe("shared topic rows", () => {
  it("orders a flat list as a tree with depths, keeping the list order among siblings", () => {
    const rows = sharedTopicRows([t("b"), t("a"), t("a2", "a"), t("a1", "a"), t("x", "a1")]);
    expect(rows.map((r) => `${r.depth}:${r.topic.slug}`)).toEqual(["0:b", "0:a", "1:a2", "1:a1", "2:x"]);
  });

  it("drops no topic: a missing parent makes a root, a cycle is cut", () => {
    const rows = sharedTopicRows([t("orphan", "gone"), t("c1", "c2"), t("c2", "c1")]);
    expect(rows.map((r) => r.topic.slug).sort()).toEqual(["c1", "c2", "orphan"]);
  });
});

describe("cross-space paths", () => {
  it("normalize like the server's cross_links paths", () => {
    expect(crossLinkKey("/@Pub/Analyses/a/#x")).toBe("/@pub/analyses/a");
    expect(crossLinkKey("/@pub/topics/t/overview/p?y=1")).toBe("/@pub/topics/t/overview/p");
  });

  it("build reader routes", () => {
    expect(sharedPath("pub", "analysis", "a")).toBe("/@pub/analyses/a");
    expect(sharedPath("pub", "topic", "t")).toBe("/@pub/topics/t");
    expect(sharedPath("pub", "overview", "t/p")).toBe("/@pub/topics/t/overview/p");
  });
});
