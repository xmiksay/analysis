import type { components, paths } from "./schema";

/** Body of every non-2xx `/api` response. */
export type ErrorBody = components["schemas"]["ErrorBody"];

/** `status` 0: the request got no response (network down, aborted). */
export class ApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    /** `validation` only: field name → reason code. */
    public readonly fields: Record<string, string> = {},
  ) {
    super(`API error ${status}: ${code}`);
    this.name = "ApiError";
  }
}

type Method = "get" | "post" | "put" | "delete";
type Mutation = Exclude<Method, "get">;

/** The JSON body of an operation's 200 or 201 response; `undefined` for a body-less (204) one. */
type JsonOk<Op> = Op extends { responses: { 200: { content: { "application/json": infer T } } } }
  ? T
  : Op extends { responses: { 201: { content: { "application/json": infer T } } } }
    ? T
    : undefined;

type JsonBody<Op> = Op extends { requestBody: { content: { "application/json": infer B } } } ? B : undefined;

/** `{user_id}` placeholders of a path template. */
type ParamNames<S> = S extends `${string}{${infer N}}${infer Rest}` ? N | ParamNames<Rest> : never;

/** The methods a path documents. */
type MethodsOf<P extends keyof paths> = { [M in Mutation]: paths[P][M] extends undefined ? never : M }[Mutation];

type Op<P extends keyof paths, M extends Method> = NonNullable<paths[P][M]>;

type SendOptions<P extends keyof paths, M extends Mutation> = ([ParamNames<P>] extends [never]
  ? { params?: undefined }
  : { params: Record<ParamNames<P>, string> }) &
  (JsonBody<Op<P, M>> extends undefined ? { body?: undefined } : { body: JsonBody<Op<P, M>> });

/** Options are only required when the path has placeholders or the operation takes a body. */
type SendArgs<P extends keyof paths, M extends Mutation> =
  Record<string, never> extends SendOptions<P, M> ? [options?: SendOptions<P, M>] : [options: SendOptions<P, M>];

async function errorOf(res: Response): Promise<ApiError> {
  try {
    const body = (await res.json()) as Partial<ErrorBody>;
    if (typeof body.code === "string") return new ApiError(res.status, body.code, body.fields ?? {});
  } catch {
    // Not JSON (a proxy error page): fall through to a generic code.
  }
  return new ApiError(res.status, `http_${res.status}`);
}

async function request(url: string, init: RequestInit): Promise<unknown> {
  // `new Headers` accepts every HeadersInit shape (object, Headers, [k, v][]); a spread would not.
  const headers = new Headers(init.headers);
  if (!headers.has("Accept")) headers.set("Accept", "application/json");
  if (init.body !== undefined && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  let res: Response;
  try {
    res = await fetch(url, { ...init, headers });
  } catch {
    throw new ApiError(0, "network");
  }
  if (!res.ok) throw await errorOf(res);
  return res.status === 204 ? undefined : res.json();
}

/** `GET` a documented path; the result type follows the path. */
export async function get<P extends keyof paths>(path: P, init?: RequestInit): Promise<JsonOk<Op<P, "get">>> {
  return (await request(path, { ...init, method: "GET" })) as JsonOk<Op<P, "get">>;
}

/** `POST`/`PUT`/`DELETE` a documented path; `params` fill its `{placeholders}`, `body` is sent as JSON. */
export async function send<P extends keyof paths, M extends MethodsOf<P>>(
  method: M,
  path: P,
  ...[options]: SendArgs<P, M>
): Promise<JsonOk<Op<P, M>>> {
  const params: Record<string, string> = options?.params ?? {};
  const url = path.replace(/\{(\w+)\}/g, (_, name: string) => encodeURIComponent(params[name] ?? ""));
  const body = options?.body === undefined ? undefined : JSON.stringify(options.body);
  return (await request(url, { method: method.toUpperCase(), body })) as JsonOk<Op<P, M>>;
}
