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
  (JsonBody<Op<P, M>> extends undefined ? { body?: undefined } : { body: JsonBody<Op<P, M>> }) & {
    /** Empty strings and `undefined` are left out of the URL (`DELETE …/points?from=&to=`). */
    query?: QueryOf<Op<P, M>>;
  };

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

/** The response status with its JSON body (`undefined` for a 204). */
export type Sent<T> = { status: number; body: T };

/** A 2xx response, else an `ApiError` (a failure's body is the JSON `ErrorBody`). */
async function fetchOk(url: string, init: RequestInit): Promise<Response> {
  // `new Headers` accepts every HeadersInit shape (object, Headers, [k, v][]); a spread would not.
  const headers = new Headers(init.headers);
  if (!headers.has("Accept")) headers.set("Accept", "application/json");
  // A FormData body sets its own multipart type (with the boundary); only JSON strings are labelled here.
  if (typeof init.body === "string" && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  let res: Response;
  try {
    res = await fetch(url, { ...init, headers });
  } catch {
    // Aborted by the caller (it went away): not a failure to report.
    throw new ApiError(0, init.signal?.aborted ? "aborted" : "network");
  }
  if (!res.ok) throw await errorOf(res);
  return res;
}

async function request(url: string, init: RequestInit): Promise<Sent<unknown>> {
  const res = await fetchOk(url, init);
  return { status: res.status, body: res.status === 204 ? undefined : await res.json() };
}

/** One `; name=value` parameter (value a quoted string or a token), anchored where the previous one ended. */
const DISPOSITION_PARAM = /\s*;\s*([^\s=;"]+)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^\s;"]*))\s*/y;

/**
 * The parameters of a `Content-Disposition` header, names lowercased, the first of a repeated name kept. Parsed
 * one parameter after another so text inside a quoted value is never read as a parameter; a malformed one ends it.
 */
function dispositionParams(header: string): Map<string, string> {
  const params = new Map<string, string>();
  const re = new RegExp(DISPOSITION_PARAM);
  re.lastIndex = header.indexOf(";");
  if (re.lastIndex < 0) return params;
  for (let m = re.exec(header); m; m = re.exec(header)) {
    const name = m[1]!.toLowerCase();
    if (!params.has(name)) params.set(name, m[2] !== undefined ? m[2].replace(/\\(.)/g, "$1") : (m[3] ?? ""));
  }
  return params;
}

/** The file name of a `Content-Disposition` header: the exact `filename*` (UTF-8) before the ASCII `filename`. */
export function dispositionName(header: string | null): string | null {
  if (!header) return null;
  const params = dispositionParams(header);
  const exact = /^UTF-8'[^']*'(.+)$/i.exec(params.get("filename*") ?? "");
  if (exact?.[1]) {
    try {
      return decodeURIComponent(exact[1]);
    } catch {
      // A malformed escape: fall back to the ASCII name.
    }
  }
  return params.get("filename") || null;
}

/** The query parameters an operation documents. */
type QueryOf<Op> = Op extends { parameters: { query?: infer Q } } ? Q : never;

type GetOptions<P extends keyof paths> = ([ParamNames<P>] extends [never]
  ? { params?: undefined }
  : { params: Record<ParamNames<P>, string> }) & {
  /** Empty strings and `undefined` are left out of the URL. */
  query?: QueryOf<Op<P, "get">>;
} & Omit<RequestInit, "method" | "body">;

type GetArgs<P extends keyof paths> =
  Record<string, never> extends GetOptions<P> ? [options?: GetOptions<P>] : [options: GetOptions<P>];

function fillPath(path: string, params: Record<string, string> = {}): string {
  return path.replace(/\{(\w+)\}/g, (_, name: string) => encodeURIComponent(params[name] ?? ""));
}

function withQuery(url: string, query: object | undefined): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value !== undefined && value !== null && value !== "") search.append(key, String(value));
  }
  const qs = search.toString();
  return qs ? `${url}?${qs}` : url;
}

/** `GET` a documented path; `params` fill its `{placeholders}`, `query` its query string; the result type follows the path. */
export async function get<P extends keyof paths>(path: P, ...[options]: GetArgs<P>): Promise<JsonOk<Op<P, "get">>> {
  const { params, query, ...init } = (options ?? {}) as GetOptions<P>;
  const url = withQuery(fillPath(path, params as Record<string, string> | undefined), query);
  return (await request(url, { ...init, method: "GET" })).body as JsonOk<Op<P, "get">>;
}

/** A file download (`GET`): its bytes and the server's file name, if it gave one; a failure is an `ApiError`. */
export async function download<P extends keyof paths>(path: P, ...[options]: GetArgs<P>): Promise<{ blob: Blob; filename: string | null }> {
  const { params, query, ...init } = (options ?? {}) as GetOptions<P>;
  const url = withQuery(fillPath(path, params as Record<string, string> | undefined), query);
  const headers = new Headers(init.headers);
  if (!headers.has("Accept")) headers.set("Accept", "*/*");
  const res = await fetchOk(url, { ...init, method: "GET", headers });
  return { blob: await res.blob(), filename: dispositionName(res.headers.get("Content-Disposition")) };
}

/**
 * `send` with the response status: an upsert answers `201` when it created the record, `200` when it merged into
 * an existing one.
 */
export async function sendStatus<P extends keyof paths, M extends MethodsOf<P>>(
  method: M,
  path: P,
  ...[options]: SendArgs<P, M>
): Promise<Sent<JsonOk<Op<P, M>>>> {
  const url = withQuery(fillPath(path, options?.params), options?.query);
  const body = options?.body === undefined ? undefined : JSON.stringify(options.body);
  return (await request(url, { method: method.toUpperCase(), body })) as Sent<JsonOk<Op<P, M>>>;
}

/** An upsert's answer: the record saved and whether it was created (`201`) or merged into (`200`). */
export type Upserted<T> = { saved: T; created: boolean };

/** `sendStatus` of an upsert, its status read as `created`. */
export async function upsert<P extends keyof paths, M extends MethodsOf<P>>(
  method: M,
  path: P,
  ...args: SendArgs<P, M>
): Promise<Upserted<JsonOk<Op<P, M>>>> {
  const { status, body } = await sendStatus(method, path, ...args);
  return { saved: body, created: status === 201 };
}

/** `POST`/`PUT`/`DELETE` a documented path; `params` fill its `{placeholders}`, `body` is sent as JSON. */
export async function send<P extends keyof paths, M extends MethodsOf<P>>(
  method: M,
  path: P,
  ...args: SendArgs<P, M>
): Promise<JsonOk<Op<P, M>>> {
  return (await sendStatus(method, path, ...args)).body;
}

/**
 * `POST` a `multipart/form-data` body (a file upload) with the response status; the browser sets the boundary.
 * `signal` aborts it (an `ApiError` of code `aborted`).
 */
export async function sendForm<P extends keyof paths>(path: P, form: FormData, signal?: AbortSignal): Promise<Sent<JsonOk<Op<P, "post">>>> {
  return (await request(path, { method: "POST", body: form, signal })) as Sent<JsonOk<Op<P, "post">>>;
}

/**
 * `POST` a JSON body to an operation that answers a non-JSON body (`POST /api/render`: an SVG): its text and
 * headers. A failure is an `ApiError` (its body is JSON); `signal` aborts it (code `aborted`).
 */
export async function postText<P extends keyof paths>(
  path: P,
  body: JsonBody<Op<P, "post">>,
  { accept = "*/*", signal, query }: { accept?: string; signal?: AbortSignal; query?: QueryOf<Op<P, "post">> } = {},
): Promise<{ text: string; headers: Headers }> {
  const url = withQuery(path, query);
  const res = await fetchOk(url, { method: "POST", body: JSON.stringify(body), headers: { Accept: accept }, signal });
  return { text: await res.text(), headers: res.headers };
}
