// SPDX-License-Identifier: MIT
// A REST client typed after an OpenAPI document – of any server, not kernoid's alone: `paths` as openapi-typescript
// writes it says, for each path and method, the parameters, the body and the answers. A call puts the path parameters
// into the path, the query into the URL and the body as JSON, and answers with the data of a success or the error of a
// failure – as JSON, or the text when it is not JSON. It throws only when there was no answer, or a success could not be
// read.

export type Method = "get" | "put" | "post" | "delete" | "patch";

/** The paths that have an operation for the method. */
export type PathsFor<Paths, M extends Method> = {
  [P in keyof Paths]: Paths[P] extends Record<M, object> ? P : never;
}[keyof Paths] &
  string;

/** What the document says of a path and method. */
export type Operation<Paths, P extends keyof Paths, M extends Method> = Paths[P] extends Record<M, infer O> ? O : never;

/** The path, query and header parameters an operation has, as optional as the document makes them. */
type ParamsOf<O> = O extends { parameters: infer P }
  ? { [K in keyof P as K extends "path" | "query" | "header" ? ([P[K]] extends [undefined] ? never : K) : never]: P[K] }
  : object;

/** The content of a body or an answer, whichever media type it has. */
type Content<R> = R extends { content: infer C } ? C[keyof C] : undefined;

type BodyOf<O> = O extends { requestBody: { content: infer C } }
  ? { body: C[keyof C] }
  : O extends { requestBody?: infer R }
    ? [NonNullable<R>] extends [never]
      ? object
      : { body?: Content<NonNullable<R>> }
    : object;

type ParamsPart<O> = keyof ParamsOf<O> extends never ? object : object extends ParamsOf<O> ? { params?: ParamsOf<O> } : { params: ParamsOf<O> };

/** What a call needs besides its path. */
export type Needs<O> = ParamsPart<O> & BodyOf<O>;

type Success = 200 | 201 | 202 | 203 | 204 | 205 | 206 | "2XX";

/** The content of an operation's successful answers (`undefined` for those without a body). */
export type DataOf<O> = O extends { responses: infer R } ? { [S in keyof R & Success]: Content<R[S]> }[keyof R & Success] : never;
/** The content of an operation's failures. */
export type ErrorOf<O> = O extends { responses: infer R } ? { [S in Exclude<keyof R, Success>]: Content<R[S]> }[Exclude<keyof R, Success>] : never;

/** How the data of a success is read. */
export interface Reading<Data> {
  /** The default. */
  json: Data;
  text: string;
  blob: Blob;
  arrayBuffer: ArrayBuffer;
  /** Unread, to be read piece by piece. */
  stream: ReadableStream<Uint8Array> | null;
}
export type ParseAs = keyof Reading<unknown>;

/**
 * The answer to a call. A failure's `error` has the type the document gives it; one the document does not know – a proxy's
 * page, for example – may be any text, and one without a body is empty or `undefined`. `response.ok` says for certain which it is.
 */
export type Result<O, As extends ParseAs = "json"> =
  | { data: Reading<DataOf<O>>[As]; error?: never; response: Response }
  | { data?: never; error: ErrorOf<O>; response: Response };

/** Headers by name; `undefined` leaves one as it is, `null` takes it away. */
export type HeaderValues = Headers | Record<string, string | number | boolean | null | undefined>;

/** What a call may have besides what it needs: what `fetch` takes (`signal`, `cache` …), and: */
export interface CallOptions<As extends ParseAs = "json"> extends Omit<RequestInit, "body" | "headers" | "method"> {
  headers?: HeaderValues;
  /** Writes the body in place of JSON – a `FormData` is sent as it is without –; say as what with `content-type`. */
  bodySerializer?: (body: unknown) => BodyInit;
  parseAs?: As;
}

type Args<O, As extends ParseAs> = object extends Needs<O> ? [init?: Needs<O> & CallOptions<As>] : [init: Needs<O> & CallOptions<As>];

type Call<Paths, M extends Method> = <P extends PathsFor<Paths, M>, As extends ParseAs = "json">(
  path: P,
  ...init: Args<Operation<Paths, P, M>, As>
) => Promise<Result<Operation<Paths, P, M>, As>>;

/** Sees every request before it is sent, and every answer before it is read; may put another in its place. */
export interface Middleware {
  onRequest?(call: { request: Request }): Request | undefined | void | Promise<Request | undefined | void>;
  onResponse?(call: { request: Request; response: Response }): Response | undefined | void | Promise<Response | undefined | void>;
}

export interface Client<Paths> {
  GET: Call<Paths, "get">;
  PUT: Call<Paths, "put">;
  POST: Call<Paths, "post">;
  PATCH: Call<Paths, "patch">;
  DELETE: Call<Paths, "delete">;
  /** Adds middleware: requests go through it in this order, answers in the opposite one. */
  use(...middleware: Middleware[]): void;
}

/** What every request has: what `fetch` takes (`credentials` …), and: */
export interface ClientOptions extends Omit<RequestInit, "body" | "headers" | "method"> {
  /** What the paths are below: an origin, a path of the page's own, or both. Empty, or `/`, for the page's origin. */
  baseUrl?: string;
  /** Headers every request carries – as a function, asked for at each request. */
  headers?: HeaderValues | (() => HeaderValues);
  /** Defaults to the global `fetch`. */
  fetch?: (request: Request) => Promise<Response>;
}

interface Params {
  path?: object;
  query?: object;
  header?: object;
}

type AnyInit = CallOptions<ParseAs> & { params?: Params; body?: unknown };

/** The path with its parameters put in, each encoded as one segment, and the query; a list repeats its name. */
function address(path: string, params: Params): string {
  const values = (params.path ?? {}) as Record<string, unknown>;
  const filled = path.replace(/\{([^{}]+)\}/g, (whole, name: string) => {
    const value = values[name];
    return value === undefined || value === null ? whole : encodeURIComponent(single(name, value));
  });
  const query: string[] = [];
  for (const [name, value] of Object.entries(params.query ?? {}) as [string, unknown][]) {
    for (const one of Array.isArray(value) ? (value as unknown[]) : [value]) {
      if (one !== undefined && one !== null) query.push(`${encodeURIComponent(name)}=${encodeURIComponent(single(name, one))}`);
    }
  }
  return query.length > 0 ? `${filled}?${query.join("&")}` : filled;
}

function single(name: string, value: unknown): string {
  if (typeof value === "object") throw new TypeError(`the parameter ${name} is not a single value`);
  return String(value);
}

/** Headers of several sources, the later ones win. */
function merged(...sources: (HeaderValues | undefined)[]): Headers {
  const headers = new Headers();
  for (const source of sources) {
    for (const [name, value] of source instanceof Headers ? source.entries() : Object.entries(source ?? {})) {
      if (value === null) headers.delete(name);
      else if (value !== undefined) headers.set(name, String(value));
    }
  }
  return headers;
}

/** A body as JSON – but a form, which has a format of its own, as it is. */
function json(body: unknown): BodyInit {
  return body instanceof FormData ? body : JSON.stringify(body);
}

/** The content of a failure: JSON, or its text when it is not. */
function parsed(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/** A client of the API whose types openapi-typescript wrote: `createClient<paths>({ baseUrl: "/" })`. */
export function createClient<Paths>(options: ClientOptions = {}): Client<Paths> {
  const { baseUrl = "", headers: common, fetch: fetcher, ...defaults } = options;
  const base = baseUrl.replace(/\/+$/, "");
  const middleware: Middleware[] = [];

  async function call(method: string, path: string, init: AnyInit = {}) {
    const { params = {}, body, headers, bodySerializer = json, parseAs = "json", ...rest } = init;
    const written = body === undefined ? undefined : bodySerializer(body);
    // The browser itself names the type of a form, with its boundary.
    const type = written === undefined || written instanceof FormData ? {} : { "content-type": "application/json" };
    const all = merged(type, typeof common === "function" ? common() : common, headers, params.header as HeaderValues | undefined);
    const sent: RequestInit = { ...defaults, ...rest, method, headers: all };
    if (written !== undefined) sent.body = written;

    let request = new Request(base + address(path, params), sent);
    for (const { onRequest } of middleware) request = (await onRequest?.({ request })) ?? request;
    let response = await (fetcher ? fetcher(request) : fetch(request));
    for (const { onResponse } of [...middleware].reverse()) response = (await onResponse?.({ request, response })) ?? response;

    if (response.status === 204 || response.headers.get("content-length") === "0") {
      return response.ok ? { data: undefined, response } : { error: undefined, response };
    }
    if (!response.ok) return { error: parsed(await response.text()), response };
    if (parseAs === "stream") return { data: response.body, response };
    if (parseAs !== "json") return { data: await response[parseAs](), response };
    const text = await response.text();
    return { data: text ? (JSON.parse(text) as unknown) : undefined, response };
  }

  const method = (name: string) => (path: string, init?: AnyInit) => call(name, path, init);
  return {
    GET: method("GET"),
    PUT: method("PUT"),
    POST: method("POST"),
    PATCH: method("PATCH"),
    DELETE: method("DELETE"),
    use: (...added: Middleware[]) => void middleware.push(...added),
  } as unknown as Client<Paths>;
}
