import { DurableObject } from "cloudflare:workers";
import { apnsConfigured, sendPush } from "./apns";
import { b64urlDecode, b64urlEncode } from "./b64";
import { ctx, equalBytes, idFromPub, randomBytes, sha256, verifyP256 } from "./crypto";
import type { Env } from "./env";
import { DAY_MS, HOUR_MS, MINUTE_MS } from "./limiter";
import {
  DAEMON_PEER,
  FRAME_WINDOW_MS,
  FRAMES_PER_WINDOW,
  HELLO_DEADLINE_MS,
  MAX_UNAUTH_PER_IP,
  MAX_UNAUTH_PER_NET,
  MAX_UNAUTH_SOCKETS,
  budgetFor,
  KIND_DATA,
  KIND_PEER_STATE,
  MAX_DEVICES,
  MAX_FRAME,
  COLLAPSE_ID_RE,
  MAX_PUSH_PAYLOAD,
  NONCE_LEN,
  PAIRING_CLOSE_GRACE_MS,
  PAIRING_FAILS_PER_IP_PER_MIN,
  PAIRING_MAX_MS,
  PAIRING_SKEW_MS,
  PEER_LEN,
  PUSHES_PER_IP_PER_DAY,
  PUSHES_PER_ROOM_PER_HOUR,
  PUSHES_PER_TOKEN_PER_HOUR,
  ROOM_TTL_MS,
  ROOMS_PER_IP_PER_DAY,
  clientRateLimitKey,
  networkKey,
  roomFromPath,
  storedRateLimitKey,
  type ErrorCode,
} from "./protocol";

type Role = "daemon" | "device" | "pairing";

/** Per-socket state, kept across hibernation with serializeAttachment. */
interface Attachment {
  room: string;
  ip: string;
  /** Challenge nonce (base64url) until the hello succeeds. */
  nonce?: string;
  role?: Role;
  /** base64url of the 16-byte peer id (device id or pairing session id). */
  peer?: string;
  /** Data-frame window start and count. */
  dw: number;
  dn: number;
  /** Data bytes in the window (absent on sockets from an older relay). */
  db?: number;
  /** Control-frame window start and count. */
  cw: number;
  cn: number;
  /** Accept time (ms), for the hello deadline. */
  opened_at?: number;
  /** Closed by the relay; it no longer counts as a live socket. */
  ended?: boolean;
  /** Pairing close grace deadline for older daemon ordering. */
  closing_at?: number;
}

interface DeviceList {
  version: number;
  /** device id -> compressed public key (base64url). Names are not kept. */
  ids: Record<string, string>;
}

/** Slots stored by an older relay also carry a `tries` count; it is ignored. */
interface PairingSlot {
  token_hash: string;
  expires_ms: number;
}

/** Fixed-window push count for this room. */
interface PushWindow {
  w: number;
  n: number;
}

const K_DAEMON = "daemon_pub";
const K_DEVICES = "devices";
const K_PAIRING = "pairing";
const K_PAIRING_VERSION = "pairing_version";
const K_LAST_HELLO = "last_hello";
const K_PUSH_WINDOW = "push_window";
const seqKey = (device: string) => `seq:${device}`;

const enc = new TextEncoder();

class FrameError extends Error {
  constructor(
    readonly code: ErrorCode,
    readonly close: boolean,
  ) {
    super(code);
  }
}

function parseJson(text: string): Record<string, unknown> {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    throw new FrameError("bad_frame", true);
  }
  if (typeof v !== "object" || v === null || Array.isArray(v)) {
    throw new FrameError("bad_frame", true);
  }
  return v as Record<string, unknown>;
}

function bytesField(o: Record<string, unknown>, key: string, len?: number): Uint8Array {
  const b = b64urlDecode(o[key]);
  if (!b || (len !== undefined && b.length !== len)) throw new FrameError("bad_frame", true);
  return b;
}

function peerStateFrame(peer: Uint8Array, online: boolean): Uint8Array {
  const out = new Uint8Array(1 + PEER_LEN + 1);
  out[0] = KIND_PEER_STATE;
  out.set(peer, 1);
  out[1 + PEER_LEN] = online ? 1 : 0;
  return out;
}

export class Room extends DurableObject<Env> {
  private tail: Promise<void> = Promise.resolve();

  constructor(state: DurableObjectState, env: Env) {
    super(state, env);
    // Answered by the runtime without waking the object.
    state.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  /** Runs state changes one at a time: reads and writes never interleave. */
  private async locked<T>(run: () => Promise<T>): Promise<T> {
    const previous = this.tail;
    let release!: () => void;
    this.tail = new Promise<void>((resolve) => {
      release = resolve;
    });
    await previous;
    try {
      return await run();
    } finally {
      release();
    }
  }

  async fetch(request: Request): Promise<Response> {
    const room = roomFromPath(new URL(request.url).pathname);
    if (!room) return new Response("not found", { status: 404 });
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response("expected websocket", { status: 426 });
    }
    const ip = clientRateLimitKey(request.headers.get("CF-Connecting-IP"));
    if (!ip) return new Response("missing client ip", { status: 400 });
    const pending = this.ctx.getWebSockets().filter((ws) => {
      const a = ws.deserializeAttachment() as Attachment | null;
      return a !== null && !a.role && !a.ended;
    });
    // One IP key cannot hold more than a few hello slots in a room.
    const mine = pending.filter(
      (ws) => (ws.deserializeAttachment() as Attachment).ip === ip,
    ).length;
    if (mine >= MAX_UNAUTH_PER_IP) {
      return new Response("rate_limited", { status: 429 });
    }
    this.makeRoom(pending, networkKey(ip));
    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];
    const now = Date.now();
    this.ctx.acceptWebSocket(server);
    const nonce = b64urlEncode(randomBytes(NONCE_LEN));
    const att: Attachment = {
      room,
      ip,
      nonce,
      dw: 0,
      dn: 0,
      db: 0,
      cw: 0,
      cn: 0,
      opened_at: now,
    };
    server.serializeAttachment(att);
    server.send(JSON.stringify({ t: "challenge", nonce }));
    await this.armAlarm(now);
    return new Response(null, { status: 101, webSocket: client });
  }

  /** Closes pending sockets so one more from network `net` fits. A full room
   * or /48 closes old sockets instead of refusing new ones, and always from
   * the network that holds the most, so one /48 only evicts its own. */
  private makeRoom(pending: WebSocket[], net: string): void {
    const openedAt = (ws: WebSocket) => (ws.deserializeAttachment() as Attachment).opened_at ?? 0;
    const nets = new Map<string, WebSocket[]>();
    for (const ws of [...pending].sort((a, b) => openedAt(a) - openedAt(b))) {
      const stored = (ws.deserializeAttachment() as Attachment).ip;
      const key = networkKey(storedRateLimitKey(stored) ?? "legacy:unknown");
      const list = nets.get(key);
      if (list) list.push(ws);
      else nets.set(key, [ws]);
    }
    let total = pending.length;
    const evictOldest = (list: WebSocket[]) => {
      const old = list.shift()!;
      total -= 1;
      this.trySend(old, JSON.stringify({ t: "error", code: "bad_frame" }));
      this.kick(old, 1008, "evicted");
    };
    const own = nets.get(net) ?? [];
    while (own.length >= MAX_UNAUTH_PER_NET) evictOldest(own);
    while (total >= MAX_UNAUTH_SOCKETS) {
      // On a tie, the network with the oldest socket (map order).
      let most: WebSocket[] = [];
      for (const list of nets.values()) if (list.length > most.length) most = list;
      evictOldest(most);
    }
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    const att = ws.deserializeAttachment() as Attachment | null;
    if (!att) return;
    try {
      const size = typeof message === "string" ? enc.encode(message).length : message.byteLength;
      if (size > MAX_FRAME) throw new FrameError("too_large", true);
      if (!att.role) {
        if (!att.nonce || typeof message !== "string") throw new FrameError("bad_frame", true);
        if (
          att.opened_at !== undefined &&
          Date.now() - att.opened_at > HELLO_DEADLINE_MS
        ) {
          throw new FrameError("bad_frame", true);
        }
        await this.hello(ws, message);
        return;
      }
      const now = Date.now();
      if (typeof message === "string") {
        if (now - att.cw >= FRAME_WINDOW_MS) {
          att.cw = now;
          att.cn = 0;
        }
        if (++att.cn > FRAMES_PER_WINDOW) throw new FrameError("rate_limited", true);
        ws.serializeAttachment(att);
        if (att.role !== "daemon") throw new FrameError("bad_frame", true);
        await this.control(ws, att, message);
      } else {
        if (now - att.dw >= FRAME_WINDOW_MS) {
          att.dw = now;
          att.dn = 0;
          att.db = 0;
        }
        const budget = budgetFor(att.role);
        att.db = (att.db ?? 0) + size;
        if (++att.dn > budget.frames || att.db > budget.bytes) {
          throw new FrameError("rate_limited", true);
        }
        ws.serializeAttachment(att);
        this.route(ws, att, new Uint8Array(message));
      }
    } catch (e) {
      if (!(e instanceof FrameError)) throw e;
      this.sendError(ws, e.code, e.close);
    }
  }

  async webSocketClose(ws: WebSocket, code: number): Promise<void> {
    try {
      ws.close(code === 1005 || code === 1006 ? 1000 : code, "closed");
    } catch {
      // Already closed.
    }
    this.gone(ws);
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    this.gone(ws);
  }

  /** Deletes the room when no hello came for 30 days or none ever did, and sweeps
   * unauthenticated sockets past the hello deadline (alarm-based: no JS
   * timers that hibernation would lose). */
  async alarm(): Promise<void> {
    const now = Date.now();
    let nextDue: number | undefined;
    for (const ws of this.ctx.getWebSockets()) {
      const att = ws.deserializeAttachment() as Attachment | null;
      if (!att || att.ended) continue;
      if (att.role === "pairing" && att.closing_at !== undefined) {
        if (now >= att.closing_at) {
          this.sendError(ws, "pairing_closed", true);
        } else {
          nextDue = nextDue === undefined ? att.closing_at : Math.min(nextDue, att.closing_at);
        }
        continue;
      }
      if (att.role) continue;
      const deadline = (att.opened_at ?? now) + HELLO_DEADLINE_MS;
      if (now >= deadline) {
        this.trySend(ws, JSON.stringify({ t: "error", code: "bad_frame" }));
        this.kick(ws, 1008, "hello timeout");
      } else {
        nextDue = nextDue === undefined ? deadline : Math.min(nextDue, deadline);
      }
    }
    const last = (await this.ctx.storage.get<number>(K_LAST_HELLO)) ?? 0;
    if (last > 0) {
      const due = last + ROOM_TTL_MS;
      if (now >= due) {
        for (const ws of this.ctx.getWebSockets()) this.kick(ws, 1001, "room expired");
        await this.ctx.storage.deleteAlarm();
        await this.ctx.storage.deleteAll();
        return;
      }
      const next = nextDue === undefined ? due : Math.min(nextDue, due);
      if (next > now) await this.ctx.storage.setAlarm(next);
      else await this.ctx.storage.deleteAlarm();
      return;
    }
    if (nextDue !== undefined && nextDue > now) {
      await this.ctx.storage.setAlarm(nextDue);
    } else {
      await this.deleteUnused();
    }
  }

  /** Deletes the storage of a room that never had a hello. A hello can be in
   * progress, so this waits for the lock and checks again. */
  private async deleteUnused(): Promise<void> {
    await this.locked(async () => {
      const used = await this.ctx.storage.get([K_LAST_HELLO, K_DAEMON]);
      // No await between this check and the deletes: a socket accepted later
      // sets its alarm after them.
      const open = this.ctx.getWebSockets().some((ws) => {
        const a = ws.deserializeAttachment() as Attachment | null;
        return a !== null && !a.ended;
      });
      if (used.size > 0 || open) {
        await this.armAlarm(Date.now());
        return;
      }
      await Promise.all([this.ctx.storage.deleteAlarm(), this.ctx.storage.deleteAll()]);
    });
  }

  /** Schedules the earliest pending hello deadline or room expiry. */
  private async armAlarm(now: number): Promise<void> {
    let next = Infinity;
    for (const ws of this.ctx.getWebSockets()) {
      const a = ws.deserializeAttachment() as Attachment | null;
      if (!a || a.ended) continue;
      if (a.role === "pairing" && a.closing_at !== undefined) {
        if (a.closing_at < next) next = a.closing_at;
      } else if (!a.role) {
        const deadline = (a.opened_at ?? now) + HELLO_DEADLINE_MS;
        if (deadline < next) next = deadline;
      }
    }
    const last = (await this.ctx.storage.get<number>(K_LAST_HELLO)) ?? 0;
    if (last > 0) {
      const due = last + ROOM_TTL_MS;
      if (due < next) next = due;
    }
    if (next !== Infinity) await this.ctx.storage.setAlarm(next);
  }

  // ---- hello ----

  private async hello(ws: WebSocket, text: string): Promise<void> {
    await this.locked(() => this.helloLocked(ws, text));
  }

  private async helloLocked(ws: WebSocket, text: string): Promise<void> {
    // Another event can finish a hello while this one waits for the lock.
    const att = ws.deserializeAttachment() as Attachment | null;
    // An evicted or timed-out socket is ended and cannot finish a hello.
    if (!att || att.role !== undefined || !att.nonce || att.ended) {
      throw new FrameError("bad_frame", true);
    }
    const f = parseJson(text);
    if (f.t !== "hello") throw new FrameError("bad_frame", true);
    const nonce = b64urlDecode(att.nonce)!;
    const room = att.room;
    // Migrate attachments from before per-IP keys: raw addresses normalize,
    // and the old "unknown"/invalid fallback uses one shared legacy bucket.
    att.ip = storedRateLimitKey(att.ip) ?? "legacy:unknown";
    let peer: Uint8Array;
    if (f.role === "daemon") {
      const pub = bytesField(f, "pub", 33);
      const sig = bytesField(f, "sig", 64);
      if ((await idFromPub(pub)) !== room) throw new FrameError("bad_sig", true);
      if (!(await verifyP256(pub, sig, ctx("auth", room, nonce)))) {
        throw new FrameError("bad_sig", true);
      }
      if ((await this.ctx.storage.get<string>(K_DAEMON)) === undefined) {
        const limiter = this.env.IP_LIMITER.get(this.env.IP_LIMITER.idFromName(att.ip));
        if (!(await limiter.hit("room", ROOMS_PER_IP_PER_DAY, DAY_MS))) {
          throw new FrameError("rate_limited", true);
        }
        await this.ctx.storage.put(K_DAEMON, b64urlEncode(pub));
      }
      peer = DAEMON_PEER;
    } else if (f.role === "device") {
      const pub = bytesField(f, "pub", 33);
      const sig = bytesField(f, "sig", 64);
      if ((await this.ctx.storage.get<string>(K_DAEMON)) === undefined) {
        throw new FrameError("no_room", true);
      }
      const id = await idFromPub(pub);
      const list = await this.ctx.storage.get<DeviceList>(K_DEVICES);
      if (!list || list.ids[id] !== b64urlEncode(pub)) throw new FrameError("unknown_device", true);
      if (!(await verifyP256(pub, sig, ctx("auth", room, nonce)))) {
        throw new FrameError("bad_sig", true);
      }
      peer = b64urlDecode(id)!;
    } else if (f.role === "pairing") {
      const token = bytesField(f, "token", 32);
      if ((await this.ctx.storage.get<string>(K_DAEMON)) === undefined) {
        throw new FrameError("no_room", true);
      }
      const slot = await this.ctx.storage.get<PairingSlot>(K_PAIRING);
      if (!slot || Date.now() >= slot.expires_ms) {
        throw new FrameError("pairing_closed", true);
      }
      // Wrong tokens never close the slot (a 256-bit token cannot be guessed);
      // they are only limited per IP key, so nobody can burn another's pairing.
      const limiter = this.env.IP_LIMITER.get(this.env.IP_LIMITER.idFromName(att.ip));
      if (!(await limiter.under("pair", PAIRING_FAILS_PER_IP_PER_MIN, MINUTE_MS))) {
        throw new FrameError("rate_limited", true);
      }
      if (!equalBytes(await sha256(token), b64urlDecode(slot.token_hash)!)) {
        await limiter.hit("pair", PAIRING_FAILS_PER_IP_PER_MIN, MINUTE_MS);
        throw new FrameError("bad_sig", true);
      }
      await this.ctx.storage.delete(K_PAIRING);
      peer = randomBytes(PEER_LEN);
    } else {
      throw new FrameError("bad_frame", true);
    }

    const role = f.role as Role;
    const peerId = b64urlEncode(peer);
    // One socket per daemon and per device: a new hello replaces the old socket.
    const replaced: WebSocket[] = role === "pairing" ? [] : this.sockets(role, peerId);
    if (role !== "pairing") {
      const old = replaced.filter((other) => other !== ws);
      if (old.length > 0) {
        // A replaced device socket leaves the daemon's old Noise session
        // stale. Tell the daemon it went offline BEFORE clearing the old
        // socket's role, then kick it.
        if (role === "device") {
          const daemon = this.daemonSocket();
          if (daemon) this.trySend(daemon, peerStateFrame(peer, false));
        }
        for (const other of old) this.kick(other, 4000, "replaced");
      }
    }
    att.nonce = undefined;
    att.role = role;
    att.peer = peerId;
    ws.serializeAttachment(att);
    await this.touch();

    let peerOnline: boolean;
    if (role === "daemon") {
      const clients = [...this.sockets("device"), ...this.sockets("pairing")];
      peerOnline = clients.length > 0;
      // A new daemon socket has no Noise session with the connected phones.
      // Tell them the daemon went offline so they start a new session.
      for (const c of clients) this.trySend(c, peerStateFrame(DAEMON_PEER, false));
      for (const c of clients) this.trySend(c, peerStateFrame(DAEMON_PEER, true));
    } else {
      const daemon = this.daemonSocket();
      peerOnline = daemon !== null;
      if (daemon) this.trySend(daemon, peerStateFrame(peer, true));
    }
    ws.send(
      JSON.stringify({
        t: "ok",
        peer_online: peerOnline,
        ...(role === "daemon" ? { pairing_version: true } : {}),
      }),
    );
  }

  private async touch(): Promise<void> {
    const now = Date.now();
    await this.ctx.storage.put(K_LAST_HELLO, now);
    await this.armAlarm(now);
  }

  // ---- daemon control frames ----

  private async control(ws: WebSocket, att: Attachment, text: string): Promise<void> {
    const f = parseJson(text);
    const daemonPub = b64urlDecode(await this.ctx.storage.get<string>(K_DAEMON));
    if (!daemonPub) throw new FrameError("no_room", true);
    const kind = f.t;
    if (kind !== "devices" && kind !== "pairing" && kind !== "push") {
      throw new FrameError("bad_frame", false);
    }
    const field = kind === "devices" ? "list" : kind === "pairing" ? "slot" : "req";
    const body = b64urlDecode(f[field]);
    const sig = b64urlDecode(f.sig);
    if (!body || !sig) throw new FrameError("bad_frame", false);
    if (!(await verifyP256(daemonPub, sig, ctx(kind, att.room, body)))) {
      throw new FrameError("bad_sig", false);
    }
    let inner: Record<string, unknown>;
    try {
      inner = parseJson(new TextDecoder("utf-8", { fatal: true, ignoreBOM: false }).decode(body));
    } catch {
      throw new FrameError("bad_frame", false);
    }
    if (kind === "devices") await this.setDevices(inner);
    else if (kind === "pairing") await this.setPairing(inner);
    else await this.push(ws, att, inner);
  }

  private async setDevices(o: Record<string, unknown>): Promise<void> {
    await this.locked(() => this.setDevicesLocked(o));
  }

  private async setDevicesLocked(o: Record<string, unknown>): Promise<void> {
    const version = o.version;
    const devices = o.devices;
    if (
      typeof version !== "number" ||
      !Number.isSafeInteger(version) ||
      version < 0 ||
      !Array.isArray(devices) ||
      devices.length > MAX_DEVICES
    ) {
      throw new FrameError("bad_frame", false);
    }
    const ids: Record<string, string> = {};
    for (const d of devices) {
      if (typeof d !== "object" || d === null) throw new FrameError("bad_frame", false);
      const { id, pub } = d as Record<string, unknown>;
      const pubBytes = b64urlDecode(pub);
      if (typeof id !== "string" || !pubBytes || pubBytes.length !== 33) {
        throw new FrameError("bad_frame", false);
      }
      if ((await idFromPub(pubBytes)) !== id) throw new FrameError("bad_frame", false);
      ids[id] = pub as string;
    }
    const old = await this.ctx.storage.get<DeviceList>(K_DEVICES);
    if (old && version <= old.version) throw new FrameError("bad_frame", false);
    await this.ctx.storage.put(K_DEVICES, { version, ids } satisfies DeviceList);
    if (old) {
      for (const id of Object.keys(old.ids)) {
        if (!ids[id]) await this.ctx.storage.delete(seqKey(id));
      }
    }
    for (const ws of this.sockets("device")) {
      const peer = (ws.deserializeAttachment() as Attachment).peer!;
      if (!ids[peer]) {
        // Tell the daemon the removed device went offline before the socket
        // role is cleared and the device is kicked.
        const daemon = this.daemonSocket();
        const peerBytes = b64urlDecode(peer);
        if (daemon && daemon !== ws && peerBytes) {
          this.trySend(daemon, peerStateFrame(peerBytes, false));
        }
        this.sendError(ws, "unknown_device", false);
        this.kick(ws, 4001, "revoked");
      }
    }
  }

  /** Closes all pairing WebSockets at once, telling the daemon each went
   * offline before its role is cleared. Used when a new slot replaces one. */
  private closePairingSockets(): void {
    for (const ws of this.sockets("pairing")) {
      const att = ws.deserializeAttachment() as Attachment | null;
      if (!att || att.ended) continue;
      this.trySend(ws, JSON.stringify({ t: "error", code: "pairing_closed" }));
      if (att.peer) {
        const daemon = this.daemonSocket();
        const peer = b64urlDecode(att.peer);
        if (daemon && peer) this.trySend(daemon, peerStateFrame(peer, false));
      }
      this.kick(ws, 1008, "pairing_closed");
    }
  }

  /** Ends a closed slot's pairing sockets after a short grace, so an older
   * daemon that sends `paired` after the close frame still reaches the phone. */
  private deferClosePairingSockets(now: number): void {
    for (const ws of this.sockets("pairing")) {
      const att = ws.deserializeAttachment() as Attachment | null;
      if (!att || att.ended) continue;
      if (att.closing_at === undefined) {
        att.closing_at = now + PAIRING_CLOSE_GRACE_MS;
        ws.serializeAttachment(att);
      }
    }
  }

  private async setPairing(o: Record<string, unknown>): Promise<void> {
    await this.locked(() => this.setPairingLocked(o));
  }

  private async setPairingLocked(o: Record<string, unknown>): Promise<void> {
    const hasVersion = Object.prototype.hasOwnProperty.call(o, "version");
    let version: number | undefined;
    const last = (await this.ctx.storage.get<number>(K_PAIRING_VERSION)) ?? 0;
    if (!hasVersion) {
      // Once a versioned slot exists, an older unversioned frame is a replay
      // or downgrade attempt. Unversioned rooms stay compatible with old daemons.
      if (last > 0) throw new FrameError("bad_frame", false);
    } else {
      const v = o.version;
      if (typeof v !== "number" || !Number.isSafeInteger(v) || v < 0) {
        throw new FrameError("bad_frame", false);
      }
      if (v <= last) throw new FrameError("bad_frame", false);
      version = v;
    }
    if (Object.keys(o).length === 0 || (version !== undefined && Object.keys(o).length === 1)) {
      await this.ctx.storage.delete(K_PAIRING);
      this.deferClosePairingSockets(Date.now());
      await this.armAlarm(Date.now());
      if (version !== undefined) await this.ctx.storage.put(K_PAIRING_VERSION, version);
      return;
    }
    const hash = b64urlDecode(o.token_hash);
    const expires = o.expires_ms;
    const now = Date.now();
    if (
      !hash ||
      hash.length !== 32 ||
      typeof expires !== "number" ||
      !Number.isSafeInteger(expires) ||
      expires <= now ||
      expires > now + PAIRING_MAX_MS + PAIRING_SKEW_MS
    ) {
      throw new FrameError("bad_frame", false);
    }
    this.closePairingSockets();
    await this.ctx.storage.put(K_PAIRING, {
      token_hash: o.token_hash as string,
      expires_ms: expires,
    } satisfies PairingSlot);
    if (version !== undefined) await this.ctx.storage.put(K_PAIRING_VERSION, version);
  }

  private async push(ws: WebSocket, att: Attachment, o: Record<string, unknown>): Promise<void> {
    const room = att.room;
    const { device, apns_token, payload, seq, collapse } = o;
    const payloadBytes = b64urlDecode(payload);
    if (
      typeof device !== "string" ||
      typeof apns_token !== "string" ||
      !/^(?:[0-9a-fA-F]{2}){8,100}$/.test(apns_token) ||
      !payloadBytes ||
      payloadBytes.length > MAX_PUSH_PAYLOAD ||
      typeof seq !== "number" ||
      !Number.isSafeInteger(seq) ||
      seq <= 0 ||
      (collapse !== undefined && (typeof collapse !== "string" || !COLLAPSE_ID_RE.test(collapse)))
    ) {
      throw new FrameError("bad_frame", false);
    }
    // A signed request is sent at most once: seq must grow per device.
    const refused = await this.locked(async () => {
      const list = await this.ctx.storage.get<DeviceList>(K_DEVICES);
      if (!list || !list.ids[device]) return "unknown_device" as const;
      const last = await this.ctx.storage.get<number>(seqKey(device));
      if (last !== undefined && seq <= last) return "bad_frame" as const;
      await this.ctx.storage.put(seqKey(device), seq);
      return null;
    });
    if (refused !== null) throw new FrameError(refused, false);
    if (!apnsConfigured(this.env)) {
      ws.send(JSON.stringify({ t: "error", code: "push_failed", seq, status: 0 }));
      return;
    }
    // The operator's APNs key is not an open relay: pushes are budgeted per
    // room, IP key and device token. The reason is the relay's own, not from APNs.
    if (!(await this.pushBudget(att.ip, apns_token))) {
      ws.send(
        JSON.stringify({ t: "error", code: "push_failed", seq, status: 429, reason: "rate_limited" }),
      );
      return;
    }
    let status: number;
    try {
      status = (await sendPush(this.env, apns_token, payload as string, room, undefined, collapse as string | undefined)).status;
    } catch {
      status = 0;
    }
    if (status !== 200) {
      // Only a coarse class, for the daemon's error text. A failure still
      // tells the sender that this token was refused (docs/PHONE_RELAY.md).
      const coarse = status >= 500 ? 500 : status >= 400 ? 400 : 0;
      this.trySend(ws, JSON.stringify({ t: "error", code: "push_failed", seq, status: coarse }));
    }
  }

  /** Counts one push against the room's hourly, the IP key's daily and the
   * device token's hourly budget. */
  private async pushBudget(ip: string, apnsToken: string): Promise<boolean> {
    const roomOk = await this.locked(async () => {
      const w = Math.floor(Date.now() / HOUR_MS);
      const rec = await this.ctx.storage.get<PushWindow>(K_PUSH_WINDOW);
      const cur: PushWindow = rec && rec.w === w ? rec : { w, n: 0 };
      if (cur.n >= PUSHES_PER_ROOM_PER_HOUR) return false;
      cur.n += 1;
      await this.ctx.storage.put(K_PUSH_WINDOW, cur);
      return true;
    });
    if (!roomOk) return false;
    const limiter = this.env.IP_LIMITER.get(this.env.IP_LIMITER.idFromName(ip));
    if (!(await limiter.hit("push", PUSHES_PER_IP_PER_DAY, DAY_MS))) return false;
    // Keyed by hash: the token itself is never stored. Lower case, because the
    // same token in another case is the same phone.
    const hash = b64urlEncode(await sha256(enc.encode(apnsToken.toLowerCase())));
    const phone = this.env.IP_LIMITER.get(this.env.IP_LIMITER.idFromName(`apns:${hash}`));
    return phone.hit("push", PUSHES_PER_TOKEN_PER_HOUR, HOUR_MS);
  }

  // ---- data frames ----

  private route(ws: WebSocket, att: Attachment, frame: Uint8Array): void {
    if (frame.length < 1 + PEER_LEN || frame[0] !== KIND_DATA) {
      throw new FrameError("bad_frame", true);
    }
    const peer = frame.subarray(1, 1 + PEER_LEN);
    if (att.role === "daemon") {
      const target = this.peerSocket(b64urlEncode(peer));
      if (!target || !this.trySend(target, frame)) {
        this.trySend(ws, peerStateFrame(peer, false));
        return;
      }
      return;
    }
    const daemon = this.daemonSocket();
    if (!daemon) {
      this.trySend(ws, peerStateFrame(DAEMON_PEER, false));
      return;
    }
    const out = frame.slice();
    out.set(b64urlDecode(att.peer)!, 1);
    if (!this.trySend(daemon, out)) {
      this.trySend(ws, peerStateFrame(DAEMON_PEER, false));
    }
  }

  // ---- sockets ----

  private sockets(role: Role, peer?: string): WebSocket[] {
    return this.ctx.getWebSockets().filter((ws) => {
      const a = ws.deserializeAttachment() as Attachment | null;
      return a?.role === role && (peer === undefined || a.peer === peer);
    });
  }

  private daemonSocket(): WebSocket | null {
    return this.sockets("daemon")[0] ?? null;
  }

  private peerSocket(peer: string): WebSocket | null {
    return this.sockets("device", peer)[0] ?? this.sockets("pairing", peer)[0] ?? null;
  }

  /** Notifies the other side that this socket's peer went offline. */
  private gone(ws: WebSocket): void {
    const att = ws.deserializeAttachment() as Attachment | null;
    if (!att) return;
    if (!att.role || !att.peer) {
      ws.serializeAttachment({ ...att, role: undefined, ended: true });
      return;
    }
    // Notify the other side BEFORE clearing the role.
    if (att.role === "daemon") {
      if (this.sockets("daemon").some((o) => o !== ws)) {
        ws.serializeAttachment({ ...att, role: undefined, ended: true });
        return;
      }
      for (const c of [...this.sockets("device"), ...this.sockets("pairing")]) {
        this.trySend(c, peerStateFrame(DAEMON_PEER, false));
      }
    } else {
      if (!this.sockets(att.role, att.peer).some((o) => o !== ws)) {
        const daemon = this.daemonSocket();
        if (daemon) this.trySend(daemon, peerStateFrame(b64urlDecode(att.peer)!, false));
      }
    }
    ws.serializeAttachment({ ...att, role: undefined, ended: true });
  }

  /** Closes a socket from the relay side; it no longer counts as online. */
  private kick(ws: WebSocket, code: number, reason: string): void {
    const att = ws.deserializeAttachment() as Attachment | null;
    if (att) ws.serializeAttachment({ ...att, role: undefined, ended: true });
    try {
      ws.close(code, reason);
    } catch {
      // Already closed.
    }
  }

  private sendError(ws: WebSocket, code: ErrorCode, close: boolean): void {
    this.trySend(ws, JSON.stringify({ t: "error", code }));
    if (close) {
      const wasOnline = (ws.deserializeAttachment() as Attachment | null)?.role !== undefined;
      if (wasOnline) this.gone(ws);
      this.kick(ws, code === "too_large" ? 1009 : 1008, code);
    }
  }

  private trySend(ws: WebSocket, data: string | Uint8Array): boolean {
    try {
      ws.send(data);
      return true;
    } catch {
      // Socket is closing.
      return false;
    }
  }
}
