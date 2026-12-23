import { b64urlDecode } from "./b64";

export const MAX_FRAME = 64 * 1024;
export const NONCE_LEN = 32;
export const PEER_LEN = 16;
export const KIND_DATA = 1;
export const KIND_PEER_STATE = 2;

export const SOCKETS_PER_IP_PER_MIN = 20;
/** New sockets one IPv6 /48 may open per minute, over all its /64 keys. */
export const SOCKETS_PER_NET_PER_MIN = 240;
/** Control frames (daemon text frames) per window. */
export const FRAMES_PER_WINDOW = 60;
export const FRAME_WINDOW_MS = 10_000;

/** Data-frame budget per socket and window, by role (terminal streams). */
export interface Budget {
  frames: number;
  bytes: number;
}
export const DAEMON_BUDGET: Budget = { frames: 2400, bytes: 16 * 1024 * 1024 };
export const DEVICE_BUDGET: Budget = { frames: 600, bytes: 2 * 1024 * 1024 };

/** The data budget of a role. A pairing socket gets the device budget. */
export function budgetFor(role: string | undefined): Budget {
  return role === "daemon" ? DAEMON_BUDGET : DEVICE_BUDGET;
}
export const ROOMS_PER_IP_PER_DAY = 10;
/** Wrong pairing tokens one IP key may send per minute; then `rate_limited`. */
export const PAIRING_FAILS_PER_IP_PER_MIN = 10;
export const PAIRING_MAX_MS = 10 * 60_000;
/** Allowed clock skew between daemon and relay on `expires_ms`. */
export const PAIRING_SKEW_MS = 60_000;
export const ROOM_TTL_MS = 30 * 86_400_000;
export const MAX_PUSH_PAYLOAD = 3 * 1024;
/** Optional push `collapse`: base64url, 1..64 bytes (the APNs collapse-id limit). */
export const COLLAPSE_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;
/** APNs requests one room may send per hour. */
export const PUSHES_PER_ROOM_PER_HOUR = 600;
/** APNs requests one IP key (the daemon's) may send per UTC day, over all its rooms. */
export const PUSHES_PER_IP_PER_DAY = 5000;
/** APNs requests for one device token per hour, over all rooms. It is above the
 * room budget, so one room alone cannot use up a phone's pushes. */
export const PUSHES_PER_TOKEN_PER_HOUR = 1200;
export const MAX_DEVICES = 64;
/** Unauthenticated sockets must send a valid hello within this time. */
export const HELLO_DEADLINE_MS = 30_000;
/** Most unauthenticated sockets one room keeps at the same time; a new one
 * past this closes the oldest of the network that holds the most. */
export const MAX_UNAUTH_SOCKETS = 32;
/** Most unauthenticated sockets one IP key may hold in one room. */
export const MAX_UNAUTH_PER_IP = 4;
/** Most unauthenticated sockets one IPv6 /48 keeps in one room; a new one past
 * this closes the oldest of that /48 only. */
export const MAX_UNAUTH_PER_NET = 8;
/** Pairing sockets stay open this long after a close frame so an older
 * daemon's encrypted `paired` frame can arrive first. */
export const PAIRING_CLOSE_GRACE_MS = 1500;

/** The `peer` value that stands for the daemon in frames sent to devices. */
export const DAEMON_PEER = new Uint8Array(PEER_LEN);

export type ErrorCode =
  | "bad_sig"
  | "unknown_device"
  | "no_room"
  | "pairing_closed"
  | "rate_limited"
  | "too_large"
  | "bad_frame"
  | "push_failed";

const ROUTE = /^\/v1\/rooms\/([^/]+)\/ws$/;

function parseIPv4(text: string): number[] | null {
  const parts = text.split(".");
  if (parts.length !== 4) return null;
  const octets: number[] = [];
  for (const part of parts) {
    if (!/^[0-9]{1,3}$/.test(part)) return null;
    const value = Number(part);
    if (value > 255) return null;
    octets.push(value);
  }
  return octets;
}

function parseIPv6(text: string): number[] | null {
  if (!text.includes(":") || text.includes("%")) return null;
  let normalized = text;
  if (normalized.includes(".")) {
    const lastColon = normalized.lastIndexOf(":");
    if (lastColon < 0) return null;
    const v4 = parseIPv4(normalized.slice(lastColon + 1));
    if (!v4) return null;
    const high = ((v4[0]! << 8) | v4[1]!).toString(16);
    const low = ((v4[2]! << 8) | v4[3]!).toString(16);
    normalized = `${normalized.slice(0, lastColon + 1)}${high}:${low}`;
  }
  const halves = normalized.split("::");
  if (halves.length > 2) return null;
  const parseGroups = (part: string): number[] | null => {
    if (part === "") return [];
    const groups: number[] = [];
    for (const group of part.split(":")) {
      if (!/^[0-9a-fA-F]{1,4}$/.test(group)) return null;
      groups.push(parseInt(group, 16));
    }
    return groups;
  };
  if (halves.length === 2) {
    const left = parseGroups(halves[0]!);
    const right = parseGroups(halves[1]!);
    if (!left || !right) return null;
    const missing = 8 - left.length - right.length;
    if (missing < 1) return null;
    return [...left, ...new Array<number>(missing).fill(0), ...right];
  }
  const groups = parseGroups(normalized);
  if (!groups || groups.length !== 8) return null;
  return groups;
}

/**
 * Canonical rate-limit bucket for `CF-Connecting-IP`: IPv4 is exact, IPv6 is
 * grouped by its /64 prefix (one typical subscriber), and IPv4-mapped IPv6 is
 * treated as IPv4. Returns null for a missing or invalid address.
 */
export function clientRateLimitKey(header: string | null): string | null {
  const ip = header?.trim();
  if (!ip) return null;
  if (!ip.includes(":")) {
    const v4 = parseIPv4(ip);
    return v4 ? `v4:${v4.join(".")}` : null;
  }
  const groups = parseIPv6(ip);
  if (!groups) return null;
  if (groups.slice(0, 5).every((g) => g === 0) && groups[5] === 0xffff) {
    const a = groups[6]! >> 8;
    const b = groups[6]! & 0xff;
    const c = groups[7]! >> 8;
    const d = groups[7]! & 0xff;
    return `v4:${a}.${b}.${c}.${d}`;
  }
  const prefix = groups
    .slice(0, 4)
    .map((g) => g.toString(16))
    .join(":");
  return `v6:${prefix}::/64`;
}

/**
 * The wider network of a canonical rate-limit key: the /48 of an IPv6 /64 key
 * (one site can hold 65536 /64s). Any other key is its own network.
 */
export function networkKey(key: string): string {
  if (!key.startsWith("v6:") || !key.endsWith("::/64")) return key;
  return `v6:${key.slice(3, -5).split(":").slice(0, 3).join(":")}::/48`;
}

/** Rate-limit key for a stored attachment ip; validates canonical keys too. */
export function storedRateLimitKey(ip: string): string | null {
  if (ip.startsWith("v4:")) {
    const key = clientRateLimitKey(ip.slice(3));
    return key === ip ? key : null;
  }
  if (ip.startsWith("v6:")) {
    if (!ip.endsWith("::/64")) return null;
    const prefix = ip.slice(3, -5);
    const key = clientRateLimitKey(`${prefix}::`);
    return key === ip ? key : null;
  }
  // Older attachments stored a raw address or the old "unknown" fallback.
  return clientRateLimitKey(ip);
}

/** Room id from the URL path, or null when the path or id is wrong. */
export function roomFromPath(pathname: string): string | null {
  const m = ROUTE.exec(pathname);
  if (!m) return null;
  return isRoomId(m[1]) ? m[1] : null;
}

/** 22 chars of canonical base64url that decode to exactly 16 bytes. */
export function isRoomId(s: string): boolean {
  if (s.length !== 22) return false;
  const b = b64urlDecode(s);
  return b !== null && b.length === 16;
}
