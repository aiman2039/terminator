import { b64urlDecode } from "./b64";

export const MAX_FRAME = 64 * 1024;
export const NONCE_LEN = 32;
export const PEER_LEN = 16;
export const KIND_DATA = 1;
export const KIND_PEER_STATE = 2;

export const SOCKETS_PER_IP_PER_MIN = 20;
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
export const PAIRING_TRIES = 5;
export const PAIRING_MAX_MS = 10 * 60_000;
/** Allowed clock skew between daemon and relay on `expires_ms`. */
export const PAIRING_SKEW_MS = 60_000;
export const ROOM_TTL_MS = 30 * 86_400_000;
export const MAX_PUSH_PAYLOAD = 3 * 1024;
export const MAX_DEVICES = 64;
/** Unauthenticated sockets must send a valid hello within this time. */
export const HELLO_DEADLINE_MS = 30_000;
/** Most unauthenticated sockets one room accepts at the same time. */
export const MAX_UNAUTH_SOCKETS = 32;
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
