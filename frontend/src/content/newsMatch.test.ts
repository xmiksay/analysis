import { describe, expect, it } from "vitest";
import { newsSummary, topic } from "@/test/content";
import { matchesFilter, topicScope } from "./newsMatch";

describe("news filter match", () => {
  const topics = [topic("a"), topic("b", { parent: "a" }), topic("c", { parent: "b" }), topic("d")];

  it("scopes a topic with its descendants; an unknown one has no scope", () => {
    expect(topicScope(topics, "a")).toEqual(new Set(["a", "b", "c"]));
    expect(topicScope(topics, "d")).toEqual(new Set(["d"]));
    expect(topicScope(topics, "gone")).toBeNull();
  });

  it("checks the status, tag (normalized) and topic a write can change; other filters are the server's", () => {
    const row = newsSummary("n1", { status: "triaged", tags: ["x"], topics: ["c"] });
    expect(matchesFilter(row, {}, null)).toBe(true);
    expect(matchesFilter(row, { status: "new" }, null)).toBe(false);
    expect(matchesFilter(row, { status: "triaged", tag: " X " }, null)).toBe(true);
    expect(matchesFilter(row, { tag: "y" }, null)).toBe(false);
    expect(matchesFilter(row, { topic: "a" }, topicScope(topics, "a"))).toBe(true);
    expect(matchesFilter(row, { topic: "d" }, topicScope(topics, "d"))).toBe(false);
    expect(matchesFilter(row, { topic: "gone" }, null)).toBe(true);
    expect(matchesFilter({ ...row, topics: [] }, { topic: "gone" }, null)).toBe(false);
    expect(matchesFilter(row, { q: "nothing", domain: "y.cz" }, null)).toBe(true);
  });
});
