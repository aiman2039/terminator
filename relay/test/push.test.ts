import { env } from "cloudflare:test";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  APNS_TIMEOUT_MS,
  apnsHost,
  buildApnsRequest,
  JWT_MAX_AGE_S,
  providerToken,
  resetJwtCache,
  sendPush,
} from "../src/apns";
import { b64urlDecode, b64urlEncode } from "../src/b64";
import { control, roomWithDevice, sync } from "./helpers";

const TOKEN = "a1".repeat(32);

async function verifyJwt(jwt: string): Promise<{ header: any; claims: any }> {
  const [h, c, s] = jwt.split(".");
  const key = await crypto.subtle.importKey(
    "jwk",
    JSON.parse(env.TEST_APNS_PUB_JWK),
    { name: "ECDSA", namedCurve: "P-256" },
    false,
    ["verify"],
  );
  const ok = await crypto.subtle.verify(
    { name: "ECDSA", hash: "SHA-256" },
    key,
    b64urlDecode(s)!,
    new TextEncoder().encode(`${h}.${c}`),
  );
  expect(ok).toBe(true);
  const dec = (x: string) => JSON.parse(new TextDecoder().decode(b64urlDecode(x)!));
  return { header: dec(h), claims: dec(c) };
}

describe("APNs request", () => {
  beforeEach(() => resetJwtCache());

  it("builds the request from the spec", async () => {
    const jwt = await providerToken(env);
    const req = buildApnsRequest(env, TOKEN.toUpperCase(), "cGF5bG9hZA", jwt, "AAAAAAAAAAAAAAAAAAAAAA");
    expect(req.method).toBe("POST");
    expect(req.url).toBe(`https://api.push.apple.com/3/device/${TOKEN}`);
    expect(req.headers.get("authorization")).toBe(`bearer ${jwt}`);
    expect(req.headers.get("apns-topic")).toBe("com.example.terminator");
    expect(req.headers.get("apns-push-type")).toBe("alert");
    expect(await req.json()).toEqual({
      aps: { alert: { title: "Terminator", body: "New notice" }, "mutable-content": 1 },
      c: "cGF5bG9hZA",
      r: "AAAAAAAAAAAAAAAAAAAAAA",
    });
    const { header, claims } = await verifyJwt(jwt);
    expect(header).toEqual({ alg: "ES256", kid: "TESTKEYID1" });
    expect(claims.iss).toBe("TESTTEAM01");
    expect(typeof claims.iat).toBe("number");
  });

  it("selects the sandbox host by env var", () => {
    expect(apnsHost({ APNS_SANDBOX: "1" })).toBe("api.sandbox.push.apple.com");
    expect(apnsHost({ APNS_SANDBOX: "true" })).toBe("api.sandbox.push.apple.com");
    expect(apnsHost({ APNS_SANDBOX: "0" })).toBe("api.push.apple.com");
    expect(apnsHost({})).toBe("api.push.apple.com");
  });

  it("reuses the JWT for less than 50 minutes", async () => {
    const t0 = 1_800_000_000_000;
    const a = await providerToken(env, t0);
    expect(await providerToken(env, t0 + (JWT_MAX_AGE_S - 1) * 1000)).toBe(a);
    const b = await providerToken(env, t0 + JWT_MAX_AGE_S * 1000);
    expect(b).not.toBe(a);
  });

  it("passes an abort signal and times out a stalled APNs fetch", async () => {
    expect(APNS_TIMEOUT_MS).toBeGreaterThan(0);
    const seen: (AbortSignal | undefined)[] = [];
    vi.spyOn(globalThis, "fetch").mockImplementation((_input, init) => {
      const signal = (init as RequestInit | undefined)?.signal ?? undefined;
      seen.push(signal);
      return new Promise((_resolve, reject) => {
        signal?.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")));
      });
    });
    try {
      await expect(sendPush(env, TOKEN, "AA", "room", 5)).rejects.toThrow();
      expect(seen).toHaveLength(1);
      expect(seen[0]).toBeInstanceOf(AbortSignal);
      expect(seen[0]?.aborted).toBe(true);
    } finally {
      vi.restoreAllMocks();
    }
  });
});

describe("push control frame", () => {
  // Bodies are read inside the mock: they belong to the Room's I/O context.
  let calls: { url: string; headers: Headers; body: string }[] = [];
  let status = 200;

  beforeEach(() => {
    calls = [];
    status = 200;
    resetJwtCache();
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      const req = new Request(input as RequestInfo, init);
      calls.push({ url: req.url, headers: new Headers(req.headers), body: await req.text() });
      return status === 200
        ? new Response(null, { status })
        : Response.json({ reason: "Unregistered" }, { status });
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("sends a signed request to APNs once", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const payload = b64urlEncode(new Uint8Array(100).fill(1));
    const req = { device: device.id, apns_token: TOKEN, payload, seq: 1 };
    d.send(await control(daemon, "push", req));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    await sync(d);
    expect(calls[0].url).toBe(`https://api.push.apple.com/3/device/${TOKEN}`);
    expect(JSON.parse(calls[0].body).c).toBe(payload);
    expect(calls[0].headers.get("apns-topic")).toBe("com.example.terminator");
    await verifyJwt(calls[0].headers.get("authorization")!.replace("bearer ", ""));
    // A replay of the same signed request is refused.
    d.send(await control(daemon, "push", req));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    expect(calls).toHaveLength(1);
  });

  it("reports an APNs failure to the daemon", async () => {
    status = 410;
    const { daemon, device, d } = await roomWithDevice();
    const req = { device: device.id, apns_token: TOKEN, payload: "AA", seq: 7 };
    d.send(await control(daemon, "push", req));
    expect(await d.json()).toEqual({
      t: "error",
      code: "push_failed",
      seq: 7,
      status: 410,
      reason: "Unregistered",
    });
  });

  it("refuses unknown devices, big payloads and bad tokens", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const big = b64urlEncode(new Uint8Array(3 * 1024 + 1));
    d.send(await control(daemon, "push", { device: "AAAAAAAAAAAAAAAAAAAAAA", apns_token: TOKEN, payload: "AA", seq: 1 }));
    expect(await d.json()).toEqual({ t: "error", code: "unknown_device" });
    d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: big, seq: 2 }));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "push", { device: device.id, apns_token: "zz", payload: "AA", seq: 3 }));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    expect(calls).toHaveLength(0);
  });
});
