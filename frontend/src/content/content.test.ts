import { describe, expect, it } from "vitest";
import type { Topic } from "@/api/types";
import { groupByDay } from "@/format";
import { renderMarkdown } from "@/markdown/render";
import { attachmentLink, formatSize } from "./attachments";
import { lineDiff } from "./diff";
import { recordPath } from "./links";
import { readQuery, writeQuery } from "./query";
import { ancestorIds, buildTree, type TopicNode } from "./tree";

const topic = (id: string, parent_id: string | null, position = 0, title = id): Topic => ({
  id,
  slug: `s-${id}`,
  parent_id,
  parent: parent_id ? `s-${parent_id}` : null,
  position,
  title,
  description: "",
  tags: [],
  series: [],
  created_at: "2026-12-01T10:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
});

const shape = (nodes: TopicNode[]): unknown => nodes.map((n) => [n.topic.id, shape(n.children)]);

describe("buildTree", () => {
  it("nests by parent_id, ordered by position then title", () => {
    const tree = buildTree([
      topic("b", null, 1),
      topic("a", null, 1),
      topic("first", null, 0, "zzz"),
      topic("a2", "a", 0, "Beta"),
      topic("a1", "a", 0, "alpha"),
      topic("a1x", "a1", 0),
    ]);
    expect(shape(tree)).toEqual([
      ["first", []],
      ["a", [["a1", [["a1x", []]]], ["a2", []]]],
      ["b", []],
    ]);
  });

  it("makes a topic with an unknown parent a root", () => {
    expect(shape(buildTree([topic("x", "gone")]))).toEqual([["x", []]]);
  });

  it("breaks a parent cycle instead of dropping its topics", () => {
    const tree = buildTree([topic("r", null), topic("a", "b"), topic("b", "a"), topic("c", "b"), topic("s", "s")]);
    expect(shape(tree)).toEqual([
      ["a", [["b", [["c", []]]]]],
      ["r", []],
      ["s", []],
    ]);
  });

  it("lists the ancestors of a topic, nearest first", () => {
    const topics = [topic("r", null), topic("m", "r"), topic("l", "m")];
    expect(ancestorIds(topics, "s-l")).toEqual(["m", "r"]);
    expect(ancestorIds(topics, "s-r")).toEqual([]);
    expect(ancestorIds(topics, "unknown")).toEqual([]);
  });
});

describe("lineDiff", () => {
  it("marks added, removed and kept lines", () => {
    expect(lineDiff("a\nb\nc\n", "a\nB\nc\nd")).toEqual([
      { kind: "same", text: "a" },
      { kind: "del", text: "b" },
      { kind: "add", text: "B" },
      { kind: "same", text: "c" },
      { kind: "add", text: "d" },
    ]);
  });

  it("is all kept for equal texts and all added from nothing", () => {
    expect(lineDiff("x\ny", "x\ny").every((l) => l.kind === "same")).toBe(true);
    expect(lineDiff("", "x\ny")).toEqual([
      { kind: "add", text: "x" },
      { kind: "add", text: "y" },
    ]);
  });
});

describe("query", () => {
  it("reads only the known, non-empty keys", () => {
    expect(readQuery({ status: "new", q: " ", topic: ["a", "b"], other: "x" }, ["status", "q", "topic"])).toEqual({
      status: "new",
      topic: "a",
    });
  });

  it("drops empty values when writing", () => {
    expect(writeQuery({ status: "new", q: "", tag: undefined, domain: "  " })).toEqual({ status: "new" });
  });
});

describe("recordPath", () => {
  it.each([
    ["analysis", "a", "/analyses/a"],
    ["news", "n-1", "/news/n-1"],
    ["review", "t", "/topics/t/review"],
    ["overview_page", "t/p", "/topics/t/overview/p"],
    ["attachment", "6f9619ff-8b86-d011-b42d-00c04fc964ff", "/attachments/6f9619ff-8b86-d011-b42d-00c04fc964ff"],
    ["overview", "t/p", "/topics/t/overview/p"],
    ["digest", "2026-12-24T12:00:00Z", "/digests/2026-12-24T12:00:00Z"],
  ] as const)("%s %s → %s", (kind, key, path) => expect(recordPath(kind, key)).toBe(path));
});

describe("groupByDay", () => {
  it("groups consecutive items of one local day", () => {
    const items = ["2026-12-03T12:00:00Z", "2026-12-03T11:00:00Z", "2026-12-01T12:00:00Z"];
    const groups = groupByDay(items, (i) => i);
    expect(groups.map((g) => g.items.length)).toEqual([2, 1]);
    expect(groups[1]!.day).toBe("2026-12-01");
  });
});

describe("attachments", () => {
  it("formats sizes in binary units", () => {
    expect(formatSize(512, "en")).toBe("512 B");
    expect(formatSize(1536, "en")).toBe("1.5 KiB");
    expect(formatSize(50 * 1024 * 1024, "en")).toBe("50 MiB");
    expect(formatSize(150 * 1024 * 1024, "en")).toBe("150 MiB");
  });

  it("links an attachment by its title, brackets escaped", () => {
    expect(attachmentLink("Q3 [draft] \\ x", "a1")).toBe("[Q3 \\[draft\\] \\\\ x](/attachments/a1)");
    expect(attachmentLink("", "a1")).toBe("[a1](/attachments/a1)");
    expect(attachmentLink(" \n ", "a1")).toBe("[a1](/attachments/a1)");
  });

  /** The one link the markdown renders to, as `[href, text]`. */
  function rendered(title: string): [string | null, string] {
    const el = document.createElement("div");
    el.innerHTML = renderMarkdown(`See ${attachmentLink(title, "a1")} here.`);
    const links = el.querySelectorAll("a");
    expect(links).toHaveLength(1);
    return [links[0]!.getAttribute("href"), links[0]!.textContent ?? ""];
  }

  it.each([
    ["brackets", "Q3 [draft] ](x) \\", "Q3 [draft] ](x) \\"],
    ["a backtick code span", "a `](/x)` b", "a `](/x)` b"],
    ["an autolink", "<https://evil.cz/x>", "<https://evil.cz/x>"],
    ["emphasis and an entity", "*b* _i_ &amp; ~~s~~", "*b* _i_ &amp; ~~s~~"],
    ["newlines (a blank line would end the paragraph)", "Q3\n\nplan\r\n  x", "Q3 plan x"],
    ["a heading or list marker after a newline", "a\n# b\n- c", "a # b - c"],
  ])("renders the title verbatim as the link text: %s", (_, title, text) => {
    expect(rendered(title)).toEqual(["/attachments/a1", text]);
  });
});
