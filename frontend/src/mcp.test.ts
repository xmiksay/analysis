import { describe, expect, it } from "vitest";
import doc from "../../docs/api/mcp.md?raw";
import { mcpCommand, mcpUrl } from "./mcp";

describe("MCP connect command", () => {
  it("is the command docs/api/mcp.md documents, for this space's origin", () => {
    const documented = /```sh\n(claude mcp add[^`]*?)\n```/.exec(doc)?.[1];
    expect(documented).toBeDefined();
    const origin = "https://acme.analysis.sourcelab.cz";
    expect(mcpCommand(origin)).toBe(documented!.replace("https://{slug}.analysis.sourcelab.cz", origin));
  });

  it("fills in a token and points at the space's endpoint", () => {
    expect(mcpUrl("http://acme.analysis.localhost:5173")).toBe("http://acme.analysis.localhost:5173/api/mcp");
    expect(mcpCommand("http://a.b", "an_x_y")).toContain('--header "Authorization: Bearer an_x_y"');
  });
});
