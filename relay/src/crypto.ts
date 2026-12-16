import { b64urlEncode } from "./b64";

const enc = new TextEncoder();

// NIST P-256 field prime and curve constant b (a = -3).
const P = 0xffffffff00000001000000000000000000000000ffffffffffffffffffffffffn;
const B = 0x5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604bn;

function modPow(base: bigint, exp: bigint, mod: bigint): bigint {
  let result = 1n;
  base %= mod;
  while (exp > 0n) {
    if (exp & 1n) result = (result * base) % mod;
    base = (base * base) % mod;
    exp >>= 1n;
  }
  return result;
}

function toBigInt(bytes: Uint8Array): bigint {
  let v = 0n;
  for (const b of bytes) v = (v << 8n) | BigInt(b);
  return v;
}

function fromBigInt(v: bigint, len: number): Uint8Array {
  const out = new Uint8Array(len);
  for (let i = len - 1; i >= 0; i--) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

/** SEC1 compressed (33 bytes) to uncompressed (65 bytes); null if not a curve point. */
export function decompressP256(c: Uint8Array): Uint8Array | null {
  if (c.length !== 33 || (c[0] !== 2 && c[0] !== 3)) return null;
  const x = toBigInt(c.subarray(1));
  if (x >= P) return null;
  const rhs = (((x * x * x - 3n * x + B) % P) + P) % P;
  let y = modPow(rhs, (P + 1n) / 4n, P);
  if ((y * y) % P !== rhs) return null;
  if ((y & 1n) !== BigInt(c[0] & 1)) y = P - y;
  const out = new Uint8Array(65);
  out[0] = 4;
  out.set(c.subarray(1), 1);
  out.set(fromBigInt(y, 32), 33);
  return out;
}

/** SEC1 uncompressed (65 bytes) to compressed (33 bytes). */
export function compressP256(u: Uint8Array): Uint8Array {
  if (u.length !== 65 || u[0] !== 4) throw new Error("not an uncompressed P-256 point");
  const out = new Uint8Array(33);
  out[0] = (u[64] & 1) === 1 ? 3 : 2;
  out.set(u.subarray(1, 33), 1);
  return out;
}

export function concat(...parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.length;
  }
  return out;
}

/** `"terminator-relay/v1/" + label + 0x00 + room_id + 0x00 + bytes` */
export function ctx(label: string, roomId: string, bytes: Uint8Array): Uint8Array {
  return concat(
    enc.encode("terminator-relay/v1/" + label),
    new Uint8Array([0]),
    enc.encode(roomId),
    new Uint8Array([0]),
    bytes,
  );
}

export async function sha256(data: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", data));
}

/** room_id / device_id: base64url(SHA-256(pub_sec1_compressed)[0..16]). */
export async function idFromPub(pubCompressed: Uint8Array): Promise<string> {
  return b64urlEncode((await sha256(pubCompressed)).subarray(0, 16));
}

/** ECDSA P-256 SHA-256 verify of a raw 64-byte r||s signature over `data`. */
export async function verifyP256(
  pubCompressed: Uint8Array,
  sig: Uint8Array,
  data: Uint8Array,
): Promise<boolean> {
  if (sig.length !== 64) return false;
  const raw = decompressP256(pubCompressed);
  if (!raw) return false;
  try {
    const key = await crypto.subtle.importKey(
      "raw",
      raw,
      { name: "ECDSA", namedCurve: "P-256" },
      false,
      ["verify"],
    );
    return await crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, key, sig, data);
  } catch {
    return false;
  }
}

export function equalBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a[i] ^ b[i];
  return diff === 0;
}

export function randomBytes(n: number): Uint8Array {
  return crypto.getRandomValues(new Uint8Array(n));
}
