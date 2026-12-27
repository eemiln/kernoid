// SPDX-License-Identifier: MIT
import { describe, expect, expectTypeOf, it } from "vitest";

import { type ClientOptions, createClient, type Middleware } from "../src/openapi.js";

/** As openapi-typescript writes them. */
interface Paths {
  "/v1/things/{id}": {
    parameters: { query?: never; header?: never; path?: never; cookie?: never };
    get: {
      parameters: { query?: { limit?: number; after?: string | null; tag?: string[] }; header?: never; path: { id: string }; cookie?: never };
      requestBody?: never;
      responses: {
        200: { headers: { [name: string]: unknown }; content: { "application/json": { name: string } } };
        404: { headers: { [name: string]: unknown }; content: { "application/problem+json": { title: string } } };
      };
    };
    put: {
      parameters: { query?: never; header?: { "if-match"?: string }; path: { id: string }; cookie?: never };
      requestBody: { content: { "application/json": { name: string } } };
      responses: { 204: { headers: { [name: string]: unknown }; content?: never } };
    };
    post?: never;
    delete?: never;
  };
  "/v1/things": {
    parameters: { query?: never; header?: never; path?: never; cookie?: never };
    get: { parameters: { query?: never }; requestBody?: never; responses: { 200: { content: { "text/plain": string } } } };
    post: { requestBody?: { content: { "text/csv": string } }; responses: { 201: { content: { "application/json": number } } } };
  };
}

interface Form {
  "/form": { post: { requestBody: { content: { "multipart/form-data": { file: string } } }; responses: { 200: { content?: never } } } };
}

function recording(response: () => Response, options: ClientOptions = {}) {
  const seen: Request[] = [];
  const client = createClient<Paths>({
    baseUrl: "https://kernoid.test/",
    fetch: async (request) => {
      seen.push(request);
      return response();
    },
    ...options,
  });
  return { client, seen };
}

const one = { params: { path: { id: "1" } } };

describe("the client of an OpenAPI document", () => {
  it("puts path parameters in as one segment each, repeats lists and leaves empty query values out", async () => {
    const { client, seen } = recording(() => Response.json({ name: "n" }));
    await client.GET("/v1/things/{id}", { params: { path: { id: "a/b c" }, query: { limit: 5, after: null, tag: ["x&y=z", "ü"] } } });
    expect(seen[0]!.url).toBe("https://kernoid.test/v1/things/a%2Fb%20c?limit=5&tag=x%26y%3Dz&tag=%C3%BC");
    await client.GET("/v1/things/{id}", { params: { path: { id: "1" }, query: { tag: [] } } });
    expect(seen[1]!.url).toBe("https://kernoid.test/v1/things/1");
    // @ts-expect-error – an object is no query value.
    await expect(client.GET("/v1/things/{id}", { params: { path: { id: "1" }, query: { limit: {} } } })).rejects.toThrow(TypeError);
  });

  it("keeps a path in the base", async () => {
    const { client, seen } = recording(() => new Response("all"), { baseUrl: "https://kernoid.test/below/" });
    await client.GET("/v1/things", { parseAs: "text" });
    expect(seen[0]!.url).toBe("https://kernoid.test/below/v1/things");
  });

  it("sends its headers, and JSON only with a body", async () => {
    let tenant: string | undefined;
    const headers = () => ({ "kernoid-csrf": 1, "kernoid-tenant": tenant });
    const { client, seen } = recording(() => new Response(null, { status: 204 }), { credentials: "same-origin", headers });
    const result = await client.PUT("/v1/things/{id}", { ...one, body: { name: "n" } });
    expect(result).toEqual({ data: undefined, response: expect.any(Response) });
    const put = seen[0]!;
    expect(put.method).toBe("PUT");
    expect(put.headers.get("kernoid-csrf")).toBe("1");
    expect(put.headers.get("kernoid-tenant")).toBeNull();
    expect(put.headers.get("content-type")).toBe("application/json");
    expect(put.credentials).toBe("same-origin");
    expect(await put.text()).toBe('{"name":"n"}');

    tenant = "t";
    await client.PUT("/v1/things/{id}", {
      params: { path: { id: "1" }, header: { "if-match": '"7"' } },
      body: { name: "n" },
      headers: { "kernoid-csrf": null },
    });
    expect(seen[1]!.headers.get("kernoid-tenant")).toBe("t");
    expect(seen[1]!.headers.get("if-match")).toBe('"7"');
    expect(seen[1]!.headers.get("kernoid-csrf")).toBeNull();

    await client.GET("/v1/things/{id}", one);
    expect(seen[2]!.headers.get("content-type")).toBeNull();
    expect(seen[2]!.body).toBeNull();
  });

  it("sends a body of another type", async () => {
    const { client, seen } = recording(() => Response.json(2, { status: 201 }));
    const { data } = await client.POST("/v1/things", {
      headers: { "content-type": "text/csv" },
      body: "a\nb",
      bodySerializer: (body) => body as string,
    });
    expect(data).toBe(2);
    expect(seen[0]!.headers.get("content-type")).toBe("text/csv");
    expect(await seen[0]!.text()).toBe("a\nb");

    await createClient<Form>({ fetch: async (request) => (seen.push(request), new Response()), baseUrl: "https://kernoid.test" }).POST("/form", {
      body: new FormData() as unknown as { file: string },
    });
    expect(seen[1]!.headers.get("content-type")).toMatch(/^multipart\/form-data; boundary=/);
  });

  it("reads an answer as it is asked to", async () => {
    const { client } = recording(() => new Response("all"));
    expect((await client.GET("/v1/things", { parseAs: "text" })).data).toBe("all");
    expect(await (await client.GET("/v1/things", { parseAs: "blob" })).data?.text()).toBe("all");
    expect((await client.GET("/v1/things", { parseAs: "arrayBuffer" })).data?.byteLength).toBe(3);
    expect(await new Response((await client.GET("/v1/things", { parseAs: "stream" })).data).text()).toBe("all");
    await expect(client.GET("/v1/things")).rejects.toThrow(SyntaxError);
  });

  it("answers a failure with its content, or its text", async () => {
    const failing = (body: BodyInit | null, status: number) => recording(() => new Response(body, { status })).client.GET("/v1/things/{id}", one);
    const problem = await failing('{"title":"gone"}', 404);
    expect(problem).toEqual({ error: { title: "gone" }, response: expect.any(Response) });
    expect(problem.error?.title).toBe("gone");
    expect((await failing("bad gateway", 502)).error).toBe("bad gateway");
    const empty = await failing(null, 500);
    expect(empty.error).toBeFalsy();
    expect(empty.response.ok).toBe(false);
  });

  it("passes on what fetch takes, and throws what it throws", async () => {
    const { client } = recording(() => {
      throw new TypeError("offline");
    });
    await expect(client.GET("/v1/things/{id}", one)).rejects.toThrow("offline");
    const { client: other, seen } = recording(() => Response.json(null));
    await other.GET("/v1/things/{id}", { ...one, signal: AbortSignal.abort(), cache: "no-store" });
    expect(seen[0]!.signal.aborted).toBe(true);
    expect(seen[0]!.cache).toBe("no-store");
  });

  it("goes through its middleware, and back in the opposite order", async () => {
    const order: string[] = [];
    const named = (name: string): Middleware => ({
      onRequest({ request }) {
        order.push(`${name} >`);
        request.headers.append("via", name);
      },
      async onResponse({ request, response }) {
        order.push(`< ${name} ${response.status} ${request.headers.get("via")}`);
      },
    });
    const { client, seen } = recording(() => Response.json({ name: "n" }));
    client.use(named("a"), named("b"));
    await client.GET("/v1/things/{id}", one);
    expect(order).toEqual(["a >", "b >", "< b 200 a, b", "< a 200 a, b"]);

    client.use({
      onRequest: ({ request }) => new Request(`${request.url}?moved`, request),
      onResponse: () => Response.json({ name: "other" }),
    });
    expect((await client.GET("/v1/things/{id}", one)).data).toEqual({ name: "other" });
    expect(seen[1]!.url).toBe("https://kernoid.test/v1/things/1?moved");
  });

  it("is typed after the document", async () => {
    const { client } = recording(() => Response.json({ name: "n" }));
    const { data, error } = await client.GET("/v1/things/{id}", one);
    expectTypeOf(data).toEqualTypeOf<{ name: string } | undefined>();
    expectTypeOf(error).toEqualTypeOf<{ title: string } | undefined>();
    if (!error) expectTypeOf(data).toEqualTypeOf<{ name: string }>();
    const wrong = () => [
      // @ts-expect-error – no such path.
      client.GET("/v1/other"),
      // @ts-expect-error – the path has no such method.
      client.DELETE("/v1/things/{id}", one),
      // @ts-expect-error – the path parameter is missing.
      client.GET("/v1/things/{id}"),
      // @ts-expect-error – the body is missing.
      client.PUT("/v1/things/{id}", one),
      // @ts-expect-error – no such query parameter.
      client.GET("/v1/things/{id}", { params: { path: { id: "1" }, query: { limits: 1 } } }),
      // @ts-expect-error – a GET has no body.
      client.GET("/v1/things/{id}", { ...one, body: {} }),
      // @ts-expect-error – no such option.
      client.GET("/v1/things/{id}", { ...one, parse: "text" }),
    ];
    expect(wrong).toBeTypeOf("function");
  });
});
