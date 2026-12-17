import type { components, paths } from "./schema";

/** Body of every non-2xx `/api` response. */
export type ErrorBody = components["schemas"]["ErrorBody"];

/** `status` 0: the request got no response (network down, aborted). */
export class ApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
  ) {
    super(`API error ${status}: ${code}`);
    this.name = "ApiError";
  }
}

/** The JSON body of an operation's 200 response (from the generated OpenAPI types). */
type JsonOk<Op> = Op extends { responses: { 200: { content: { "application/json": infer T } } } } ? T : never;

async function errorCode(res: Response): Promise<string> {
  try {
    const body = (await res.json()) as Partial<ErrorBody>;
    if (typeof body.code === "string") return body.code;
  } catch {
    // Not JSON (a proxy error page): fall through to a generic code.
  }
  return `http_${res.status}`;
}

/** `GET` a documented path; the result type follows the path. */
export async function get<P extends keyof paths>(path: P, init?: RequestInit): Promise<JsonOk<paths[P]["get"]>> {
  // `new Headers` accepts every HeadersInit shape (object, Headers, [k, v][]); a spread would not.
  const headers = new Headers(init?.headers);
  if (!headers.has("Accept")) headers.set("Accept", "application/json");
  let res: Response;
  try {
    res = await fetch(path, { ...init, headers });
  } catch {
    throw new ApiError(0, "network");
  }
  if (!res.ok) throw new ApiError(res.status, await errorCode(res));
  return (await res.json()) as JsonOk<paths[P]["get"]>;
}
