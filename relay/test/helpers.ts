import { SELF } from "cloudflare:test";
import { b64urlDecode, b64urlEncode } from "../src/b64";
import { compressP256, ctx, idFromPub } from "../src/crypto";

export interface Key {
  kp: CryptoKeyPair;
  pub: Uint8Array;
  pubB64: string;
  id: string;
}

export async function newKey(): Promise<Key> {
  const kp = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, [
    "sign",
    "verify",
  ])) as CryptoKeyPair;
  const raw = new Uint8Array((await crypto.subtle.exportKey("raw", kp.publicKey)) as ArrayBuffer);
  const pub = compressP256(raw);
  return { kp, pub, pubB64: b64urlEncode(pub), id: await idFromPub(pub) };
}

export async function sign(key: Key, data: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(
    await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key.kp.privateKey, data),
  );
}

type Msg = string | Uint8Array;

export class Client {
  private queue: Msg[] = [];
  private waiters: ((m: Msg) => void)[] = [];
  readonly closed: Promise<{ code: number; reason: string }>;

  constructor(readonly ws: WebSocket) {
    // Newer compatibility dates deliver binary messages as Blob by default.
    ws.binaryType = "arraybuffer";
    ws.addEventListener("message", (e) => {
      const m: Msg = typeof e.data === "string" ? e.data : new Uint8Array(e.data as ArrayBuffer);
      const w = this.waiters.shift();
      if (w) w(m);
      else this.queue.push(m);
    });
    this.closed = new Promise((resolve) => {
      ws.addEventListener("close", (e) => resolve({ code: e.code, reason: e.reason }));
    });
  }

  next(timeoutMs = 3000): Promise<Msg> {
    const m = this.queue.shift();
    if (m !== undefined) return Promise.resolve(m);
    return new Promise((resolve, reject) => {
      const waiter = (msg: Msg) => {
        clearTimeout(t);
        resolve(msg);
      };
      const t = setTimeout(() => {
        const index = this.waiters.indexOf(waiter);
        if (index >= 0) this.waiters.splice(index, 1);
        reject(new Error("timeout waiting for message"));
      }, timeoutMs);
      this.waiters.push(waiter);
    });
  }

  async json(): Promise<Record<string, unknown>> {
    const m = await this.next();
    if (typeof m !== "string") throw new Error("expected text frame");
    return JSON.parse(m);
  }

  async binary(): Promise<Uint8Array> {
    const m = await this.next();
    if (typeof m === "string") throw new Error(`expected binary frame, got ${m}`);
    return m;
  }

  /** True when no message arrives within `ms`. */
  async quiet(ms = 200): Promise<boolean> {
    try {
      await this.next(ms);
      return false;
    } catch {
      return true;
    }
  }

  send(m: string | Uint8Array): void {
    this.ws.send(m);
  }

  close(): void {
    try {
      this.ws.close(1000, "done");
    } catch {
      // Already closed.
    }
  }
}

export function freshIp(): string {
  const r = () => Math.floor(Math.random() * 250) + 1;
  return `10.${r()}.${r()}.${r()}`;
}

export async function open(room: string, ip = freshIp()): Promise<Response> {
  return SELF.fetch(`https://relay.test/v1/rooms/${room}/ws`, {
    headers: { Upgrade: "websocket", "CF-Connecting-IP": ip },
  });
}

/** Opens a socket and reads the challenge nonce. */
export async function connect(room: string, ip = freshIp()): Promise<{ c: Client; nonce: Uint8Array }> {
  const res = await open(room, ip);
  if (!res.webSocket) throw new Error(`no websocket, status ${res.status}`);
  res.webSocket.accept();
  const c = new Client(res.webSocket);
  const ch = await c.json();
  if (ch.t !== "challenge") throw new Error("expected challenge");
  const nonce = b64urlDecode(ch.nonce)!;
  if (nonce.length !== 32) throw new Error("bad nonce");
  return { c, nonce };
}

export async function hello(
  role: "daemon" | "device",
  room: string,
  key: Key,
  ip?: string,
): Promise<{ c: Client; reply: Record<string, unknown> }> {
  const { c, nonce } = await connect(room, ip);
  const sig = await sign(key, ctx("auth", room, nonce));
  c.send(JSON.stringify({ t: "hello", role, pub: key.pubB64, sig: b64urlEncode(sig) }));
  return { c, reply: await c.json() };
}

export async function helloPairing(
  room: string,
  token: Uint8Array,
): Promise<{ c: Client; reply: Record<string, unknown> }> {
  const { c } = await connect(room);
  c.send(JSON.stringify({ t: "hello", role: "pairing", token: b64urlEncode(token) }));
  return { c, reply: await c.json() };
}

const enc = new TextEncoder();

/** A daemon control frame: `{"t":kind, field: B64(JSON), "sig": SIG(ctx(kind, room, bytes))}`. */
export async function control(
  daemon: Key,
  kind: "devices" | "pairing" | "push",
  body: unknown,
): Promise<string> {
  const field = kind === "devices" ? "list" : kind === "pairing" ? "slot" : "req";
  const bytes = enc.encode(JSON.stringify(body));
  const sig = await sign(daemon, ctx(kind, daemon.id, bytes));
  return JSON.stringify({ t: kind, [field]: b64urlEncode(bytes), sig: b64urlEncode(sig) });
}

export function deviceList(version: number, devices: Key[]): unknown {
  return {
    version,
    devices: devices.map((d, i) => ({ id: d.id, pub: d.pubB64, name: `phone ${i}` })),
  };
}

export function dataFrame(peer: Uint8Array, body: Uint8Array | string): Uint8Array {
  const b = typeof body === "string" ? enc.encode(body) : body;
  const out = new Uint8Array(17 + b.length);
  out[0] = 1;
  out.set(peer, 1);
  out.set(b, 17);
  return out;
}

export function idBytes(id: string): Uint8Array {
  return b64urlDecode(id)!;
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Waits until the relay handled every earlier frame of this daemon socket. */
export async function sync(d: Client): Promise<void> {
  d.send(JSON.stringify({ t: "sync" }));
  const r = await d.json();
  if (r.t !== "error" || r.code !== "bad_frame") throw new Error(`sync got ${JSON.stringify(r)}`);
}

/** A daemon with a room and one paired, connected device. */
export async function roomWithDevice(): Promise<{
  daemon: Key;
  device: Key;
  d: Client;
  p: Client;
}> {
  const daemon = await newKey();
  const device = await newKey();
  const { c: d } = await hello("daemon", daemon.id, daemon);
  d.send(await control(daemon, "devices", deviceList(1, [device])));
  await sync(d);
  const { c: p, reply } = await hello("device", daemon.id, device);
  if (reply.t !== "ok") throw new Error(`device hello failed: ${JSON.stringify(reply)}`);
  await d.binary(); // peer state: device online
  return { daemon, device, d, p };
}
