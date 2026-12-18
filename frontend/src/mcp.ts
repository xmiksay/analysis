/** The space's MCP endpoint (docs/api/mcp.md → Connecting): the space host's own origin. */
export const mcpUrl = (origin: string): string => `${origin}/api/mcp`;

/** The token placeholder of the documented command. */
export const TOKEN_PLACEHOLDER = "an_…";

/** The `claude mcp add` command exactly as docs/api/mcp.md documents it, for this space and a token. */
export function mcpCommand(origin: string, token: string = TOKEN_PLACEHOLDER): string {
  return `claude mcp add --transport http analysis ${mcpUrl(origin)} \\\n  --header "Authorization: Bearer ${token}"`;
}
