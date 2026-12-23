import { env, runDurableObjectAlarm, runInDurableObject, SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { b64urlEncode } from "../src/b64";
import { ctx, sha256 } from "../src/crypto";
import { MINUTE_MS } from "../src/limiter";
import {
  clientRateLimitKey,
  networkKey,
  SOCKETS_PER_NET_PER_MIN,
  storedRateLimitKey,
} from "../src/protocol";
import {
  Client,
  connect,
  control,
  dataFrame,
  deviceList,
  freshIp,
  hello,
  helloPairing,
  idBytes,
  newKey,
  open,
  roomWithDevice,
  sign,
  sleep,
  sync,
} from "./helpers";

const ZERO_PEER = new Uint8Array(16);

function peerState(peer: Uint8Array, online: boolean): Uint8Array {
  return new Uint8Array([2, ...peer, online ? 1 : 0]);
}

async function expirePairingGrace(daemonId: string): Promise<void> {
  const stub = env.ROOM.get(env.ROOM.idFromName(daemonId));
  await runInDurableObject(stub, (_, s) => {
    for (const ws of s.getWebSockets()) {
      const att = ws.deserializeAttachment() as Record<string, unknown> | null;
      if (att?.role === "pairing" && typeof att.closing_at === "number") {
        ws.serializeAttachment({ ...att, closing_at: Date.now() - 1 });
      }
    }
  });
  expect(await runDurableObjectAlarm(stub)).toBe(true);
}

describe("routing", () => {
  it("rejects bad paths and room ids", async () => {
    expect((await SELF.fetch("https://relay.test/")).status).toBe(404);
    expect((await open("short")).status).toBe(400);
    // 22 chars but the last char carries non-zero padding bits.
    expect((await open("AAAAAAAAAAAAAAAAAAAAAB")).status).toBe(400);
    const key = await newKey();
    const res = await SELF.fetch(`https://relay.test/v1/rooms/${key.id}/ws`);
    expect(res.status).toBe(426);
  });
});

describe("daemon hello", () => {
  it("creates the room and reports no peer", async () => {
    const daemon = await newKey();
    const { reply } = await hello("daemon", daemon.id, daemon);
    expect(reply).toEqual({ t: "ok", peer_online: false, pairing_version: true });
  });

  it("refuses a bad signature", async () => {
    const daemon = await newKey();
    const { c, nonce } = await connect(daemon.id);
    const sig = await sign(daemon, ctx("auth", daemon.id, new Uint8Array(32))); // wrong nonce
    expect(nonce.length).toBe(32);
    c.send(JSON.stringify({ t: "hello", role: "daemon", pub: daemon.pubB64, sig: b64urlEncode(sig) }));
    expect(await c.json()).toEqual({ t: "error", code: "bad_sig" });
    expect((await c.closed).code).toBe(1008);
  });

  it("refuses squatting: another key cannot own the room", async () => {
    const owner = await newKey();
    const squatter = await newKey();
    await hello("daemon", owner.id, owner);
    // Own key, someone else's room id.
    const a = await hello("daemon", owner.id, squatter);
    expect(a.reply).toEqual({ t: "error", code: "bad_sig" });
    // Owner's public key, squatter's signature.
    const { c, nonce } = await connect(owner.id);
    const sig = await sign(squatter, ctx("auth", owner.id, nonce));
    c.send(JSON.stringify({ t: "hello", role: "daemon", pub: owner.pubB64, sig: b64urlEncode(sig) }));
    expect(await c.json()).toEqual({ t: "error", code: "bad_sig" });
    // Also before the room exists.
    const fresh = await newKey();
    const b = await hello("daemon", fresh.id, squatter);
    expect(b.reply).toEqual({ t: "error", code: "bad_sig" });
  });

  it("refuses binary or malformed frames before hello", async () => {
    const daemon = await newKey();
    const { c } = await connect(daemon.id);
    c.send(new Uint8Array([1, 2, 3]));
    expect(await c.json()).toEqual({ t: "error", code: "bad_frame" });
    const { c: c2 } = await connect(daemon.id);
    c2.send("{not json");
    expect(await c2.json()).toEqual({ t: "error", code: "bad_frame" });
  });

  it("a second daemon socket replaces the first", async () => {
    const daemon = await newKey();
    const { c: first } = await hello("daemon", daemon.id, daemon);
    const { reply } = await hello("daemon", daemon.id, daemon);
    expect(reply.t).toBe("ok");
    expect((await first.closed).code).toBe(4000);
  });

  it("a new daemon socket makes connected devices reconnect", async () => {
    const { daemon, p } = await roomWithDevice();
    const { reply } = await hello("daemon", daemon.id, daemon);
    expect(reply.t).toBe("ok");
    expect(await p.binary()).toEqual(peerState(ZERO_PEER, false));
    expect(await p.binary()).toEqual(peerState(ZERO_PEER, true));
  });
});

describe("device hello", () => {
  it("needs a room", async () => {
    const ghost = await newKey();
    const device = await newKey();
    const { reply } = await hello("device", ghost.id, device);
    expect(reply).toEqual({ t: "error", code: "no_room" });
  });

  it("needs the device in the signed list", async () => {
    const daemon = await newKey();
    const device = await newKey();
    await hello("daemon", daemon.id, daemon);
    const { reply } = await hello("device", daemon.id, device);
    expect(reply).toEqual({ t: "error", code: "unknown_device" });
  });

  it("succeeds for a listed device and tells both sides", async () => {
    const { d, p } = await roomWithDevice();
    expect(p).toBeDefined();
    d.close();
    expect(await p.binary()).toEqual(peerState(ZERO_PEER, false));
  });

  it("a replacement device socket makes the daemon drop its old session", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const { reply } = await hello("device", daemon.id, device);
    expect(reply).toEqual({ t: "ok", peer_online: true });
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), false));
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), true));
  });

  it("reports peer_online to the device", async () => {
    const daemon = await newKey();
    const device = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    d.send(await control(daemon, "devices", deviceList(1, [device])));
    await sync(d);
    const { reply } = await hello("device", daemon.id, device);
    expect(reply).toEqual({ t: "ok", peer_online: true });
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), true));
  });

  it("tells the daemon the old device went offline before the new one", async () => {
    const { daemon, device, d, p } = await roomWithDevice();
    const { c: next, reply } = await hello("device", daemon.id, device);
    expect(reply).toEqual({ t: "ok", peer_online: true });
    expect((await p.closed).code).toBe(4000);
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), false));
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), true));
    next.close();
  });

  it("accepts only one of two concurrent hellos on one socket", async () => {
    const daemon = await newKey();
    const device = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    d.send(await control(daemon, "devices", deviceList(1, [device])));
    await sync(d);
    const { c, nonce } = await connect(daemon.id);
    const sig = await sign(device, ctx("auth", daemon.id, nonce));
    const frame = JSON.stringify({
      t: "hello",
      role: "device",
      pub: device.pubB64,
      sig: b64urlEncode(sig),
    });
    c.send(frame);
    c.send(frame);
    expect(await c.json()).toEqual({ t: "ok", peer_online: true });
    expect(await c.json()).toEqual({ t: "error", code: "bad_frame" });
    expect((await c.closed).code).toBe(1008);
  });

  it("refuses a bad device signature", async () => {
    const daemon = await newKey();
    const device = await newKey();
    const other = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    d.send(await control(daemon, "devices", deviceList(1, [device])));
    await sync(d);
    const { c, nonce } = await connect(daemon.id);
    const sig = await sign(other, ctx("auth", daemon.id, nonce));
    c.send(JSON.stringify({ t: "hello", role: "device", pub: device.pubB64, sig: b64urlEncode(sig) }));
    expect(await c.json()).toEqual({ t: "error", code: "bad_sig" });
  });
});

describe("device list", () => {
  it("keeps only a strictly higher version", async () => {
    const daemon = await newKey();
    const a = await newKey();
    const b = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    d.send(await control(daemon, "devices", deviceList(5, [a])));
    await sync(d);
    d.send(await control(daemon, "devices", deviceList(5, [a, b])));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "devices", deviceList(4, [a, b])));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    expect((await hello("device", daemon.id, b)).reply.code).toBe("unknown_device");
    d.send(await control(daemon, "devices", deviceList(6, [a, b])));
    await sync(d);
    expect((await hello("device", daemon.id, b)).reply.t).toBe("ok");
  });

  it("refuses a list not signed by the daemon", async () => {
    const daemon = await newKey();
    const evil = await newKey();
    const a = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const bytes = new TextEncoder().encode(JSON.stringify(deviceList(1, [a])));
    const sig = await sign(evil, ctx("devices", daemon.id, bytes));
    d.send(JSON.stringify({ t: "devices", list: b64urlEncode(bytes), sig: b64urlEncode(sig) }));
    expect(await d.json()).toEqual({ t: "error", code: "bad_sig" });
  });

  it("refuses a list whose id does not match the key", async () => {
    const daemon = await newKey();
    const a = await newKey();
    const b = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    d.send(
      await control(daemon, "devices", {
        version: 1,
        devices: [{ id: b.id, pub: a.pubB64, name: "x" }],
      }),
    );
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
  });

  it("revoke closes the removed device at once", async () => {
    const { daemon, d, p } = await roomWithDevice();
    d.send(await control(daemon, "devices", deviceList(2, [])));
    expect(await p.json()).toEqual({ t: "error", code: "unknown_device" });
    expect((await p.closed).code).toBe(4001);
  });

  it("refuses control frames from a device", async () => {
    const { daemon, p } = await roomWithDevice();
    p.send(await control(daemon, "devices", deviceList(9, [])));
    expect(await p.json()).toEqual({ t: "error", code: "bad_frame" });
  });
});

describe("pairing", () => {
  async function openSlot(expiresIn = 60_000) {
    const daemon = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const token = crypto.getRandomValues(new Uint8Array(32));
    const slot = { token_hash: b64urlEncode(await sha256(token)), expires_ms: Date.now() + expiresIn };
    d.send(await control(daemon, "pairing", slot));
    await sync(d);
    return { daemon, d, token };
  }

  it("lets the token in once, with a session peer id", async () => {
    const { daemon, d, token } = await openSlot();
    const { c: p, reply } = await helloPairing(daemon.id, token);
    expect(reply).toEqual({ t: "ok", peer_online: true });
    const online = await d.binary();
    expect(online[0]).toBe(2);
    expect(online[17]).toBe(1);
    const session = online.subarray(1, 17);
    // Data both ways through the session id.
    p.send(dataFrame(ZERO_PEER, "m1"));
    expect(await d.binary()).toEqual(dataFrame(session, "m1"));
    d.send(dataFrame(session, "m2"));
    expect(await p.binary()).toEqual(dataFrame(session, "m2"));
    // Single use.
    const again = await helloPairing(daemon.id, token);
    expect(again.reply).toEqual({ t: "error", code: "pairing_closed" });
  });

  it("lets a token in once when two hellos race", async () => {
    const { daemon, token } = await openSlot();
    const [a, b] = await Promise.all([
      helloPairing(daemon.id, token),
      helloPairing(daemon.id, token),
    ]);
    const replies = [a.reply, b.reply];
    expect(replies.filter((r) => r.t === "ok")).toHaveLength(1);
    expect(replies.filter((r) => r.t === "error" && r.code === "pairing_closed")).toHaveLength(1);
    a.c.close();
    b.c.close();
  });

  it("keeps the slot open after many wrong tokens", async () => {
    const { daemon, d, token } = await openSlot();
    for (let i = 0; i < 8; i++) {
      const bad = await helloPairing(daemon.id, crypto.getRandomValues(new Uint8Array(32)));
      expect(bad.reply).toEqual({ t: "error", code: "bad_sig" });
    }
    const late = await helloPairing(daemon.id, token);
    expect(late.reply).toEqual({ t: "ok", peer_online: true });
    late.c.close();
    d.close();
  });

  it("limits wrong tokens per IP key, not per slot", async () => {
    const { daemon, d, token } = await openSlot();
    const ip = freshIp();
    const attempt = async (t: Uint8Array, from: string) => {
      const { c } = await connect(daemon.id, from);
      c.send(JSON.stringify({ t: "hello", role: "pairing", token: b64urlEncode(t) }));
      const reply = await c.json();
      c.close();
      return reply;
    };
    for (let i = 0; i < 10; i++) {
      expect(await attempt(crypto.getRandomValues(new Uint8Array(32)), ip)).toEqual({
        t: "error",
        code: "bad_sig",
      });
    }
    expect(await attempt(crypto.getRandomValues(new Uint8Array(32)), ip)).toEqual({
      t: "error",
      code: "rate_limited",
    });
    // Another IP key still pairs with the right token.
    expect(await attempt(token, freshIp())).toEqual({ t: "ok", peer_online: true });
    d.close();
  });

  it("accepts a stored slot from an older relay with a tries count", async () => {
    const { daemon, d, token } = await openSlot();
    const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
    await runInDurableObject(stub, async (_, s) => {
      const slot = (await s.storage.get<Record<string, unknown>>("pairing"))!;
      await s.storage.put("pairing", { ...slot, tries: 4 });
    });
    const bad = await helloPairing(daemon.id, crypto.getRandomValues(new Uint8Array(32)));
    expect(bad.reply).toEqual({ t: "error", code: "bad_sig" });
    const ok = await helloPairing(daemon.id, token);
    expect(ok.reply).toEqual({ t: "ok", peer_online: true });
    ok.c.close();
    d.close();
  });

  it("closes at expiry", async () => {
    const { daemon, token } = await openSlot(300);
    await sleep(450);
    const { reply } = await helloPairing(daemon.id, token);
    expect(reply).toEqual({ t: "error", code: "pairing_closed" });
  });

  it("an empty slot closes pairing", async () => {
    const { daemon, d, token } = await openSlot();
    d.send(await control(daemon, "pairing", {}));
    await sync(d);
    const { reply } = await helloPairing(daemon.id, token);
    expect(reply).toEqual({ t: "error", code: "pairing_closed" });
  });

  it("refuses a slot more than 10 minutes ahead or in the past", async () => {
    const daemon = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const token_hash = b64urlEncode(new Uint8Array(32));
    d.send(await control(daemon, "pairing", { token_hash, expires_ms: Date.now() + 20 * 60_000 }));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "pairing", { token_hash, expires_ms: Date.now() - 1 }));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
  });

  it("needs a room and an open slot", async () => {
    const ghost = await newKey();
    expect((await helloPairing(ghost.id, new Uint8Array(32))).reply.code).toBe("no_room");
    const daemon = await newKey();
    await hello("daemon", daemon.id, daemon);
    expect((await helloPairing(daemon.id, new Uint8Array(32))).reply.code).toBe("pairing_closed");
  });
});

describe("data frames", () => {
  it("routes device to daemon with the sender id, and back", async () => {
    const { device, d, p } = await roomWithDevice();
    const id = idBytes(device.id);
    // The device cannot pick the peer: the relay writes its id.
    p.send(dataFrame(new Uint8Array(16).fill(7), "hello"));
    expect(await d.binary()).toEqual(dataFrame(id, "hello"));
    d.send(dataFrame(id, "reply"));
    expect(await p.binary()).toEqual(dataFrame(id, "reply"));
  });

  it("answers offline for a missing target and queues nothing", async () => {
    const { device, d, p } = await roomWithDevice();
    const stranger = new Uint8Array(16).fill(9);
    d.send(dataFrame(stranger, "x"));
    expect(await d.binary()).toEqual(peerState(stranger, false));
    p.close();
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), false));
    d.send(dataFrame(idBytes(device.id), "late"));
    expect(await d.binary()).toEqual(peerState(idBytes(device.id), false));
  });

  it("answers offline to a device when the daemon is away", async () => {
    const { device, daemon, d } = await roomWithDevice();
    d.close();
    const { c: p2, reply } = await hello("device", daemon.id, device);
    expect(reply).toEqual({ t: "ok", peer_online: false });
    p2.send(dataFrame(ZERO_PEER, "x"));
    expect(await p2.binary()).toEqual(peerState(ZERO_PEER, false));
  });

  it("refuses a frame over 64 KiB", async () => {
    const { d, device } = await roomWithDevice();
    d.send(dataFrame(idBytes(device.id), new Uint8Array(64 * 1024)));
    expect(await d.json()).toEqual({ t: "error", code: "too_large" });
    expect((await d.closed).code).toBe(1009);
  });

  it("refuses a short frame or a wrong kind", async () => {
    const { p } = await roomWithDevice();
    p.send(new Uint8Array([1, 2]));
    expect(await p.json()).toEqual({ t: "error", code: "bad_frame" });
    const r2 = await roomWithDevice();
    r2.p.send(peerState(ZERO_PEER, true));
    expect(await r2.p.json()).toEqual({ t: "error", code: "bad_frame" });
  });

  it("limits a device socket to 600 data frames per 10 s", async () => {
    const { d, p } = await roomWithDevice();
    for (let i = 0; i < 601; i++) p.send(dataFrame(ZERO_PEER, `f${i}`));
    for (let i = 0; i < 600; i++) expect((await d.binary())[0]).toBe(1);
    expect(await p.json()).toEqual({ t: "error", code: "rate_limited" });
    expect((await p.closed).code).toBe(1008);
  });

  it("limits a device socket to 2 MiB of data per 10 s", async () => {
    const { d, p } = await roomWithDevice();
    const body = new Uint8Array(64 * 1024 - 17);
    // 32 frames are just under 2 MiB; the 33rd is over.
    for (let i = 0; i < 33; i++) p.send(dataFrame(ZERO_PEER, body));
    for (let i = 0; i < 32; i++) expect((await d.binary())[0]).toBe(1);
    expect(await p.json()).toEqual({ t: "error", code: "rate_limited" });
    expect((await p.closed).code).toBe(1008);
  });

  it("gives the daemon socket a larger budget than a device", async () => {
    const { d, p, device } = await roomWithDevice();
    for (let i = 0; i < 700; i++) d.send(dataFrame(idBytes(device.id), `f${i}`));
    for (let i = 0; i < 700; i++) expect((await p.binary())[0]).toBe(1);
    d.send(dataFrame(idBytes(device.id), "still open"));
    expect((await p.binary())[0]).toBe(1);
  });
});

describe("client ip rate-limit keys", () => {
  it("groups IPv6 by /64, maps IPv4-mapped IPv6, and rejects missing or invalid", () => {
    const a = clientRateLimitKey("2001:db8:1:2::1");
    const b = clientRateLimitKey("2001:db8:1:2:ffff:aaaa:bbbb:cccc");
    expect(a).not.toBeNull();
    expect(a).toBe(b);
    expect(clientRateLimitKey("2001:db8:1:3::1")).not.toBe(a);
    expect(clientRateLimitKey("::ffff:192.0.2.1")).toBe(clientRateLimitKey("192.0.2.1"));
    expect(clientRateLimitKey("2001:db8:1:2::192.0.2.1")).toBe(
      clientRateLimitKey("2001:db8:1:2:c000:201::"),
    );
    for (const bad of [null, "", "unknown", "999.1.1.1", "1.2.3", "2001:db8::1::2", "gggg::1"]) {
      expect(clientRateLimitKey(bad)).toBeNull();
    }
    // Stored keys are validated, and legacy raw addresses still normalize.
    expect(storedRateLimitKey("v4:192.0.2.1")).toBe("v4:192.0.2.1");
    expect(storedRateLimitKey("v6:2001:db8:1:2::/64")).toBe("v6:2001:db8:1:2::/64");
    expect(storedRateLimitKey("192.0.2.1")).toBe("v4:192.0.2.1");
    expect(storedRateLimitKey("2001:db8:1:2::1")).toBe("v6:2001:db8:1:2::/64");
    for (const bad of [
      "unknown",
      "v4:not-an-ip",
      "v4:1.2.3.999",
      "v6:not-a-prefix::/64",
      "v6:2001:db8:1:2::1",
      "v6:2001:db8:1:2::/65",
    ]) {
      expect(storedRateLimitKey(bad)).toBeNull();
    }
  });
});

describe("limits per IP", () => {
  it("rejects a missing or invalid CF-Connecting-IP", async () => {
    const key = await newKey();
    const missing = await SELF.fetch(`https://relay.test/v1/rooms/${key.id}/ws`, {
      headers: { Upgrade: "websocket" },
    });
    expect(missing.status).toBe(400);
    const invalid = await SELF.fetch(`https://relay.test/v1/rooms/${key.id}/ws`, {
      headers: { Upgrade: "websocket", "CF-Connecting-IP": "unknown" },
    });
    expect(invalid.status).toBe(400);
    // The Durable Object enforces the same check if called directly.
    const stub = env.ROOM.get(env.ROOM.idFromName(key.id));
    const url = `https://relay.test/v1/rooms/${key.id}/ws`;
    const directMissing = await stub.fetch(new Request(url, {
      headers: { Upgrade: "websocket" },
    }));
    expect(directMissing.status).toBe(400);
    const directInvalid = await stub.fetch(new Request(url, {
      headers: { Upgrade: "websocket", "CF-Connecting-IP": "v4:not-an-ip" },
    }));
    expect(directInvalid.status).toBe(400);
  });

  it("shares the 20 socket limit across one IPv6 /64", async () => {
    const r = () => Math.floor(Math.random() * 65535).toString(16);
    const prefix = `2001:db8:${r()}:${r()}`;
    const first = `${prefix}::1`;
    const second = `${prefix}:aaaa:bbbb:cccc:dddd`;
    const other = `2001:db8:${r()}:${r()}::1`;
    const key = await newKey();
    for (let i = 0; i < 10; i++) {
      for (const ip of [first, second]) {
        const res = await open(key.id, ip);
        expect(res.status).toBe(101);
        res.webSocket!.accept();
        res.webSocket!.close(1000);
      }
    }
    expect((await open(key.id, first)).status).toBe(429);
    const fresh = await open(key.id, other);
    expect(fresh.status).toBe(101);
    fresh.webSocket!.accept();
    fresh.webSocket!.close(1000);
  });

  it("shares the daily room limit across an IPv6 /64", async () => {
    const r = () => Math.floor(Math.random() * 65535).toString(16);
    const prefix = `2001:db8:${r()}:${r()}`;
    for (let i = 0; i < 10; i++) {
      const k = await newKey();
      const ip = i < 5 ? `${prefix}::${i + 1}` : `${prefix}:aaaa::${i + 1}`;
      expect((await hello("daemon", k.id, k, ip)).reply.t).toBe("ok");
    }
    const k = await newKey();
    expect(
      (await hello("daemon", k.id, k, `${prefix}:bbbb::1`)).reply,
    ).toEqual({ t: "error", code: "rate_limited" });
  });

  it("allows 20 new sockets per minute", async () => {
    const ip = freshIp();
    const key = await newKey();
    for (let i = 0; i < 20; i++) {
      const res = await open(key.id, ip);
      expect(res.status).toBe(101);
      res.webSocket!.accept();
      res.webSocket!.close(1000);
    }
    expect((await open(key.id, ip)).status).toBe(429);
    expect((await open(key.id, freshIp())).status).toBe(101);
  });

  it("counts concurrent socket attempts without losing any", async () => {
    const ip = freshIp();
    // Different rooms: one room holds only 4 pending sockets per IP key.
    const rooms = await Promise.all(Array.from({ length: 25 }, () => newKey()));
    const results = await Promise.all(rooms.map((k) => open(k.id, ip)));
    const allowed = results.filter((r) => r.status === 101);
    expect(allowed).toHaveLength(20);
    for (const r of allowed) {
      r.webSocket!.accept();
      r.webSocket!.close(1000);
    }
    for (const r of results) {
      if (r.status !== 101) expect(r.status).toBe(429);
    }
  });

  it("allows 10 new rooms per day", async () => {
    const ip = freshIp();
    for (let i = 0; i < 10; i++) {
      const k = await newKey();
      expect((await hello("daemon", k.id, k, ip)).reply.t).toBe("ok");
    }
    const k = await newKey();
    expect((await hello("daemon", k.id, k, ip)).reply).toEqual({ t: "error", code: "rate_limited" });
  });
});

describe("room expiry", () => {
  it("deletes a room after 30 days without hello", async () => {
    const daemon = await newKey();
    const { c } = await hello("daemon", daemon.id, daemon);
    c.close();
    const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
    // Not due yet: the room stays.
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect(await runInDurableObject(stub, (_, s) => s.storage.get("daemon_pub"))).toBe(daemon.pubB64);
    await runInDurableObject(stub, async (_, s) => {
      await s.storage.put("last_hello", Date.now() - 31 * 86_400_000);
    });
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect(await runInDurableObject(stub, async (_, s) => (await s.storage.list()).size)).toBe(0);
    const device = await newKey();
    expect((await hello("device", daemon.id, device)).reply.code).toBe("no_room");
  });
});

describe("unused rooms", () => {
  const stored = (id: string) =>
    runInDurableObject(env.ROOM.get(env.ROOM.idFromName(id)), async (_, s) => ({
      keys: [...(await s.storage.list()).keys()],
      alarm: await s.storage.getAlarm(),
    }));

  it("deletes a room that never had a hello, but not while a socket is pending", async () => {
    const daemon = await newKey();
    const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
    const { c } = await connect(daemon.id);
    // Stands for anything an unused room can hold.
    await runInDurableObject(stub, (_, s) => s.storage.put("push_window", { w: 1, n: 1 }));
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect((await stored(daemon.id)).keys).toEqual(["push_window"]);
    expect((await stored(daemon.id)).alarm).not.toBeNull();
    c.close();
    await sleep(50);
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect(await stored(daemon.id)).toEqual({ keys: [], alarm: null });
    // The room still works for its real daemon.
    expect((await hello("daemon", daemon.id, daemon)).reply.t).toBe("ok");
  });

  it("keeps a room with a daemon key when its hello time is missing", async () => {
    const daemon = await newKey();
    const { c } = await hello("daemon", daemon.id, daemon);
    c.close();
    await sleep(50);
    const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
    await runInDurableObject(stub, (_, s) => s.storage.delete("last_hello"));
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect((await stored(daemon.id)).keys).toEqual(["daemon_pub"]);
  });
});

describe("IPv6 networks", () => {
  const group = () => Math.floor(Math.random() * 65535).toString(16);
  const site = () => `2001:${group()}:${group()}`;

  it("groups /64 keys by /48 and leaves other keys alone", () => {
    const key = (ip: string) => networkKey(clientRateLimitKey(ip)!);
    expect(key("2001:db8:1:2::1")).toBe("v6:2001:db8:1::/48");
    expect(key("2001:db8:1:ffff::1")).toBe(key("2001:db8:1:2::1"));
    expect(key("2001:db8:2:2::1")).not.toBe(key("2001:db8:1:2::1"));
    expect(key("2001::1")).toBe("v6:2001:0:0::/48");
    expect(key("192.0.2.1")).toBe("v4:192.0.2.1");
    expect(networkKey("legacy:unknown")).toBe("legacy:unknown");
  });

  it("limits new sockets per /48 over many /64s", async () => {
    const net = site();
    const key = networkKey(clientRateLimitKey(`${net}:1::1`)!);
    const limiter = env.IP_LIMITER.get(env.IP_LIMITER.idFromName(key));
    await runInDurableObject(limiter, async (_, s) => {
      const w = Math.floor(Date.now() / MINUTE_MS);
      await s.storage.put("sock", { w, n: SOCKETS_PER_NET_PER_MIN });
    });
    const room = (await newKey()).id;
    expect((await open(room, `${net}:1::1`)).status).toBe(429);
    expect((await open(room, `${net}:2::1`)).status).toBe(429);
    (await connect(room, `${site()}:1::1`)).c.close();
    (await connect(room)).c.close();
  });

  it("a /48 with many /64s only evicts its own pending sockets", async () => {
    const daemon = await newKey();
    const room = daemon.id;
    // The daemon connects first, so it is the oldest pending socket.
    const { c: d, nonce } = await connect(room, `${site()}:1::1`);
    const net = site();
    const flood: Client[] = [];
    for (let i = 1; i <= 40; i++) flood.push((await connect(room, `${net}:${i.toString(16)}::1`)).c);
    expect((await flood[0].closed).code).toBe(1008);
    const stub = env.ROOM.get(env.ROOM.idFromName(room));
    const live = await runInDurableObject(stub, (_, s) =>
      s.getWebSockets().filter((ws) => {
        const att = ws.deserializeAttachment() as { role?: string; ended?: boolean };
        return !att.role && !att.ended;
      }).length,
    );
    expect(live).toBe(9);
    const sig = await sign(daemon, ctx("auth", room, nonce));
    d.send(JSON.stringify({ t: "hello", role: "daemon", pub: daemon.pubB64, sig: b64urlEncode(sig) }));
    expect((await d.json()).t).toBe("ok");
    for (const c of flood) c.close();
    d.close();
  });

  it("a full room closes a socket of the network that holds the most", async () => {
    const daemon = await newKey();
    const room = daemon.id;
    const { c: d, nonce } = await connect(room);
    const flood: Client[] = [];
    for (let n = 0; n < 5; n++) {
      const net = site();
      for (let i = 1; i <= 8; i++) flood.push((await connect(room, `${net}:${i}::1`)).c);
    }
    expect((await flood[0].closed).code).toBe(1008);
    const sig = await sign(daemon, ctx("auth", room, nonce));
    d.send(JSON.stringify({ t: "hello", role: "daemon", pub: daemon.pubB64, sig: b64urlEncode(sig) }));
    expect((await d.json()).t).toBe("ok");
    for (const c of flood) c.close();
    d.close();
  });
});

describe("hardening", () => {
  it("closes pairing sockets on slot close and replacement", async () => {
    const daemon = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const token = crypto.getRandomValues(new Uint8Array(32));
    const slot = { token_hash: b64urlEncode(await sha256(token)), expires_ms: Date.now() + 60_000 };
    d.send(await control(daemon, "pairing", slot));
    await sync(d);
    const first = await helloPairing(daemon.id, token);
    expect(first.reply.t).toBe("ok");
    expect((await d.binary())[17]).toBe(1);
    // Replacing the open slot closes the old pairing socket.
    const token2 = crypto.getRandomValues(new Uint8Array(32));
    const slot2 = { token_hash: b64urlEncode(await sha256(token2)), expires_ms: Date.now() + 60_000 };
    d.send(await control(daemon, "pairing", slot2));
    expect((await d.binary())[0]).toBe(2);
    await sync(d);
    expect(await first.c.json()).toEqual({ t: "error", code: "pairing_closed" });
    expect((await first.c.closed).code).toBe(1008);
    const second = await helloPairing(daemon.id, token2);
    expect(second.reply.t).toBe("ok");
    expect((await d.binary())[17]).toBe(1);
    d.send(await control(daemon, "pairing", {}));
    await sync(d);
    // The pairing socket stays open for the grace period.
    expect(await second.c.quiet(50)).toBe(true);
    await expirePairingGrace(daemon.id);
    expect((await d.binary())[0]).toBe(2);
    expect(await second.c.json()).toEqual({ t: "error", code: "pairing_closed" });
    expect((await second.c.closed).code).toBe(1008);
  });

  it("rejects unversioned pairing frames after a versioned frame", async () => {
    const daemon = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const token = crypto.getRandomValues(new Uint8Array(32));
    const hash = b64urlEncode(await sha256(token));
    const slot = { token_hash: hash, expires_ms: Date.now() + 60_000 };
    d.send(await control(daemon, "pairing", { ...slot, version: 1 }));
    await sync(d);
    // Unversioned open and close frames are refused once a version exists.
    d.send(await control(daemon, "pairing", slot));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "pairing", {}));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    // A strictly higher versioned frame still works.
    d.send(await control(daemon, "pairing", { ...slot, version: 2 }));
    await sync(d);
    d.send(await control(daemon, "pairing", { version: 3 }));
    await sync(d);
    // Old unversioned daemons stay refused even after a versioned close.
    d.send(await control(daemon, "pairing", slot));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    // A fresh room without a version stays compatible with old unversioned daemons.
    const old = await newKey();
    const { c: d2 } = await hello("daemon", old.id, old);
    d2.send(await control(old, "pairing", slot));
    await sync(d2);
    expect((await helloPairing(old.id, token)).reply.t).toBe("ok");
  });

  it("delivers paired before a versioned close and keeps old daemon ordering working", async () => {
    for (const oldOrder of [false, true]) {
      const daemon = await newKey();
      const { c: d } = await hello("daemon", daemon.id, daemon);
      const token = crypto.getRandomValues(new Uint8Array(32));
      const slot = { version: 1, token_hash: b64urlEncode(await sha256(token)), expires_ms: Date.now() + 60_000 };
      d.send(await control(daemon, "pairing", slot));
      await sync(d);
      const { c: p, reply } = await helloPairing(daemon.id, token);
      expect(reply.t).toBe("ok");
      const online = await d.binary();
      expect(online[0]).toBe(2);
      const peer = online.subarray(1, 17);
      const paired = dataFrame(peer, "paired-push-key");
      if (oldOrder) {
        // An older daemon sends the close frame before its encrypted paired frame.
        d.send(await control(daemon, "pairing", { version: 2 }));
        d.send(paired);
      } else {
        d.send(paired);
        d.send(await control(daemon, "pairing", { version: 2 }));
      }
      expect(await p.binary()).toEqual(paired);
      await sync(d);
      await expirePairingGrace(daemon.id);
      expect(await p.json()).toEqual({ t: "error", code: "pairing_closed" });
      expect((await p.closed).code).toBe(1008);
    }
  });

  it("accepts the legacy empty close and keeps the grace period", async () => {
    const daemon = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const token = crypto.getRandomValues(new Uint8Array(32));
    const slot = { token_hash: b64urlEncode(await sha256(token)), expires_ms: Date.now() + 60_000 };
    d.send(await control(daemon, "pairing", slot));
    await sync(d);
    const { c: p, reply } = await helloPairing(daemon.id, token);
    expect(reply.t).toBe("ok");
    const online = await d.binary();
    const peer = online.subarray(1, 17);
    d.send(await control(daemon, "pairing", {}));
    d.send(dataFrame(peer, "paired"));
    expect(await p.binary()).toEqual(dataFrame(peer, "paired"));
    await expirePairingGrace(daemon.id);
    expect(await p.json()).toEqual({ t: "error", code: "pairing_closed" });
    expect((await p.closed).code).toBe(1008);
  });

  it("keeps pairing slot versions monotonic and rejects replays", async () => {
    const daemon = await newKey();
    const { c: d } = await hello("daemon", daemon.id, daemon);
    const token = crypto.getRandomValues(new Uint8Array(32));
    const hash = b64urlEncode(await sha256(token));
    const open = (version: number) => ({ version, token_hash: hash, expires_ms: Date.now() + 60_000 });
    d.send(await control(daemon, "pairing", open(1)));
    await sync(d);
    d.send(await control(daemon, "pairing", open(1)));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "pairing", { version: 1 }));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "pairing", open(2)));
    await sync(d);
    d.send(await control(daemon, "pairing", open(1)));
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(await control(daemon, "pairing", { version: 3 }));
    await sync(d);
    expect((await helloPairing(daemon.id, token)).reply.code).toBe("pairing_closed");
  });

  it("sweeps unauthenticated sockets at the hello deadline", async () => {
    const room = (await newKey()).id;
    const pending: Client[] = [];
    for (let i = 0; i < 32; i++) {
      const { c } = await connect(room);
      pending.push(c);
    }
    const stub = env.ROOM.get(env.ROOM.idFromName(room));
    await runInDurableObject(stub, (_, s) => {
      for (const ws of s.getWebSockets()) {
        const att = ws.deserializeAttachment() as Record<string, unknown>;
        ws.serializeAttachment({ ...att, opened_at: Date.now() - 31_000 });
      }
    });
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect(await pending[0].json()).toEqual({ t: "error", code: "bad_frame" });
    expect((await pending[0].closed).code).toBe(1008);
    for (const c of pending.slice(1)) c.close();
  });

  it("caps unauthenticated sockets per IP key in a room", async () => {
    const room = (await newKey()).id;
    const ip = freshIp();
    const mine: Client[] = [];
    for (let i = 0; i < 4; i++) mine.push((await connect(room, ip)).c);
    expect((await open(room, ip)).status).toBe(429);
    // Other IP keys still get in.
    const { c: other } = await connect(room);
    other.close();
    for (const c of mine) c.close();
  });

  it("a full room closes its oldest pending socket instead of refusing", async () => {
    const daemon = await newKey();
    const room = daemon.id;
    const pending: Client[] = [];
    for (let i = 0; i < 32; i++) {
      pending.push((await connect(room)).c);
      await sleep(2); // distinct opened_at
    }
    // The real daemon still connects; the oldest outsider socket is closed.
    const { c: d, reply } = await hello("daemon", room, daemon);
    expect(reply).toEqual({ t: "ok", peer_online: false, pairing_version: true });
    expect(await pending[0].json()).toEqual({ t: "error", code: "bad_frame" });
    expect((await pending[0].closed).code).toBe(1008);
    expect(await pending[1].quiet(100)).toBe(true);
    // The evicted socket is ended: it no longer counts as pending.
    const stub = env.ROOM.get(env.ROOM.idFromName(room));
    const live = await runInDurableObject(stub, (_, s) =>
      s.getWebSockets().filter((ws) => {
        const att = ws.deserializeAttachment() as { role?: string; ended?: boolean };
        return !att.role && !att.ended;
      }).length,
    );
    expect(live).toBe(31);
    for (const c of pending.slice(1)) c.close();
    d.close();
  });

  it("migrates legacy stored attachment ip keys instead of failing hello", async () => {
    const cases: [string, string][] = [
      ["unknown", "legacy:unknown"],
      ["v4:not-an-ip", "legacy:unknown"],
      ["2001:db8:1:2::1", "v6:2001:db8:1:2::/64"],
    ];
    for (const [stored, expected] of cases) {
      const daemon = await newKey();
      const { c, nonce } = await connect(daemon.id);
      const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
      await runInDurableObject(stub, (_, s) => {
        for (const ws of s.getWebSockets()) {
          const att = ws.deserializeAttachment() as Record<string, unknown>;
          ws.serializeAttachment({ ...att, ip: stored });
        }
      });
      const sig = await sign(daemon, ctx("auth", daemon.id, nonce));
      c.send(JSON.stringify({ t: "hello", role: "daemon", pub: daemon.pubB64, sig: b64urlEncode(sig) }));
      expect(await c.json(), stored).toEqual({ t: "ok", peer_online: false, pairing_version: true });
      const migrated = await runInDurableObject(stub, (_, s) => {
        const att = s.getWebSockets()[0].deserializeAttachment() as Record<string, unknown>;
        return att.ip;
      });
      expect(migrated, stored).toBe(expected);
      c.close();
    }
  });

  it("deletes per-device push seq state when a device is removed and refuses seq 0", async () => {
    const { daemon, device, d } = await roomWithDevice();
    const payload = b64urlEncode(new Uint8Array([1, 2, 3]));
    d.send(
      await control(daemon, "push", {
        device: device.id,
        apns_token: "ab".repeat(16),
        payload,
        seq: 0,
      }),
    );
    expect(await d.json()).toEqual({ t: "error", code: "bad_frame" });
    d.send(
      await control(daemon, "push", {
        device: device.id,
        apns_token: "ab".repeat(16),
        payload,
        seq: 1,
      }),
    );
    expect((await d.json()).t).toBe("error");
    const stub = env.ROOM.get(env.ROOM.idFromName(daemon.id));
    expect(
      await runInDurableObject(stub, (_, s) => s.storage.get(`seq:${device.id}`)),
    ).toBe(1);
    d.send(await control(daemon, "devices", deviceList(2, [])));
    expect((await d.binary())[0]).toBe(2);
    await sync(d);
    expect(
      await runInDurableObject(stub, (_, s) => s.storage.get(`seq:${device.id}`)),
    ).toBeUndefined();
  });
});
