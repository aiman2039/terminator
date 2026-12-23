import { env, runInDurableObject } from "cloudflare:test";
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
import { DAY_MS, HOUR_MS } from "../src/limiter";
import { sha256 } from "../src/crypto";
import {
  PUSHES_PER_IP_PER_DAY,
  PUSHES_PER_ROOM_PER_HOUR,
  PUSHES_PER_TOKEN_PER_HOUR,
} from "../src/protocol";
import { control, deviceList, freshIp, hello, newKey, roomWithDevice, sync } from "./helpers";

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

  it("reports only a coarse APNs failure class to the daemon", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const cases: [number, number][] = [
      [410, 400],
      [400, 400],
      [403, 400],
      [503, 500],
    ];
    let seq = 0;
    for (const [apns, coarse] of cases) {
      status = apns;
      seq += 1;
      d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq }));
      // No APNs `reason`: it would tell which device tokens are valid.
      expect(await d.json()).toEqual({ t: "error", code: "push_failed", seq, status: coarse });
    }
  });

  it("limits pushes per room per hour", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
    await runInDurableObject(stub, async (_, s) => {
      const w = Math.floor(Date.now() / HOUR_MS);
      await s.storage.put("push_window", { w, n: PUSHES_PER_ROOM_PER_HOUR - 1 });
    });
    d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq: 1 }));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq: 2 }));
    expect(await d.json()).toEqual({
      t: "error",
      code: "push_failed",
      seq: 2,
      status: 429,
      reason: "rate_limited",
    });
    expect(calls).toHaveLength(1);
  });

  it("limits pushes per IP key per day over all rooms", async () => {
    const ip = freshIp();
    const limiter = env.IP_LIMITER.get(env.IP_LIMITER.idFromName(`v4:${ip}`));
    await runInDurableObject(limiter, async (_, s) => {
      const w = Math.floor(Date.now() / DAY_MS);
      await s.storage.put("push", { w, n: PUSHES_PER_IP_PER_DAY });
    });
    const k = await newKey();
    const dev = await newKey();
    const { c: d } = await hello("daemon", k.id, k, ip);
    d.send(await control(k, "devices", deviceList(1, [dev])));
    await sync(d);
    d.send(await control(k, "push", { device: dev.id, apns_token: TOKEN, payload: "AA", seq: 1 }));
    expect(await d.json()).toEqual({
      t: "error",
      code: "push_failed",
      seq: 1,
      status: 429,
      reason: "rate_limited",
    });
    expect(calls).toHaveLength(0);
  });

  it("limits pushes per device token over all rooms, keyed by its hash", async () => {
    const token = "c3".repeat(32);
    const hash = b64urlEncode(await sha256(new TextEncoder().encode(token)));
    const limiter = env.IP_LIMITER.get(env.IP_LIMITER.idFromName(`apns:${hash}`));
    await runInDurableObject(limiter, async (_, s) => {
      const w = Math.floor(Date.now() / HOUR_MS);
      await s.storage.put("push", { w, n: PUSHES_PER_TOKEN_PER_HOUR - 1 });
    });
    const first = await roomWithDevice();
    first.d.send(
      await control(first.daemon, "push", { device: first.device.id, apns_token: token, payload: "AA", seq: 1 }),
    );
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    // Another room, and the token in upper case: still the same phone.
    const { daemon, device, d } = await roomWithDevice();
    d.send(
      await control(daemon, "push", { device: device.id, apns_token: token.toUpperCase(), payload: "AA", seq: 1 }),
    );
    expect(await d.json()).toEqual({
      t: "error",
      code: "push_failed",
      seq: 1,
      status: 429,
      reason: "rate_limited",
    });
    // Another phone still gets its pushes.
    d.send(await control(daemon, "push", { device: device.id, apns_token: "d4".repeat(32), payload: "AA", seq: 2 }));
    await vi.waitFor(() => expect(calls).toHaveLength(2));
    const stored = await runInDurableObject(limiter, async (_, s) => [...(await s.storage.list()).keys()]);
    expect(stored).toEqual(["push"]);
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

  it("sends a valid collapse id as apns-collapse-id and none without one", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const collapse = b64urlEncode(new Uint8Array(16).fill(7));
    d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq: 1, collapse }));
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0].headers.get("apns-collapse-id")).toBe(collapse);
    // The relay never puts it in the APNs body.
    expect(calls[0].body).not.toContain(collapse);
    d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq: 2 }));
    await vi.waitFor(() => expect(calls).toHaveLength(2));
    expect(calls[1].headers.get("apns-collapse-id")).toBeNull();
    const longest = "a".repeat(64);
    d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq: 3, collapse: longest }));
    await vi.waitFor(() => expect(calls).toHaveLength(3));
    expect(calls[2].headers.get("apns-collapse-id")).toBe(longest);
  });

  it("refuses a bad collapse id", async () => {
    const { daemon, device, d } = await roomWithDevice();
    let seq = 1;
    for (const collapse of ["", "a".repeat(65), "a b", "a+b/c=", "é", 7, null]) {
      d.send(await control(daemon, "push", { device: device.id, apns_token: TOKEN, payload: "AA", seq: seq++, collapse }));
      expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    }
    expect(calls).toHaveLength(0);
  });
});
