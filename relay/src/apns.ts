import { b64StdDecode, b64urlEncode } from "./b64";
import type { Env } from "./env";

/** APNs accepts a provider token for up to 60 minutes; renew after 50. */
export const JWT_MAX_AGE_S = 50 * 60;
/** A stalled APNs request is aborted after this long. */
export const APNS_TIMEOUT_MS = 10_000;

const enc = new TextEncoder();

interface CachedJwt {
  keyId: string;
  teamId: string;
  iat: number;
  jwt: string;
}

// In memory per isolate: shared by every Room in this isolate. Never persisted.
let cached: CachedJwt | null = null;

export function resetJwtCache(): void {
  cached = null;
}

export function apnsHost(env: Pick<Env, "APNS_SANDBOX">): string {
  const v = (env.APNS_SANDBOX ?? "").toLowerCase();
  return v === "1" || v === "true" ? "api.sandbox.push.apple.com" : "api.push.apple.com";
}

export function apnsConfigured(env: Env): boolean {
  return Boolean(env.APNS_KEY_P8 && env.APNS_KEY_ID && env.APNS_TEAM_ID && env.APNS_TOPIC);
}

async function importP8(pem: string): Promise<CryptoKey> {
  const body = pem
    .replace(/-----BEGIN [^-]+-----/, "")
    .replace(/-----END [^-]+-----/, "");
  return crypto.subtle.importKey(
    "pkcs8",
    b64StdDecode(body),
    { name: "ECDSA", namedCurve: "P-256" },
    false,
    ["sign"],
  );
}

/** ES256 provider token. WebCrypto returns raw r||s, which is the JWS form. */
export async function makeJwt(env: Env, nowS: number): Promise<string> {
  const header = b64urlEncode(enc.encode(JSON.stringify({ alg: "ES256", kid: env.APNS_KEY_ID })));
  const claims = b64urlEncode(enc.encode(JSON.stringify({ iss: env.APNS_TEAM_ID, iat: nowS })));
  const input = `${header}.${claims}`;
  const key = await importP8(env.APNS_KEY_P8!);
  const sig = new Uint8Array(
    await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, enc.encode(input)),
  );
  return `${input}.${b64urlEncode(sig)}`;
}

export async function providerToken(env: Env, nowMs = Date.now()): Promise<string> {
  const nowS = Math.floor(nowMs / 1000);
  if (
    cached &&
    cached.keyId === env.APNS_KEY_ID &&
    cached.teamId === env.APNS_TEAM_ID &&
    nowS - cached.iat < JWT_MAX_AGE_S &&
    nowS >= cached.iat
  ) {
    return cached.jwt;
  }
  const jwt = await makeJwt(env, nowS);
  cached = { keyId: env.APNS_KEY_ID!, teamId: env.APNS_TEAM_ID!, iat: nowS, jwt };
  return jwt;
}

/**
 * The exact APNs request for one push. `payloadB64` goes into `c` unchanged.
 * `r` is the room id, so an app paired with more than one computer picks the key.
 * `collapse` (already checked: base64url, at most 64 bytes) becomes `apns-collapse-id`,
 * so a newer push of the same thread replaces the older one on the phone.
 */
export function buildApnsRequest(
  env: Env,
  apnsToken: string,
  payloadB64: string,
  jwt: string,
  room: string,
  collapse?: string,
): Request {
  const body = {
    aps: { alert: { title: "Terminator", body: "New notice" }, "mutable-content": 1 },
    c: payloadB64,
    r: room,
  };
  const headers: Record<string, string> = {
    authorization: `bearer ${jwt}`,
    "apns-topic": env.APNS_TOPIC!,
    "apns-push-type": "alert",
    "apns-priority": "10",
    "content-type": "application/json",
  };
  if (collapse !== undefined) headers["apns-collapse-id"] = collapse;
  return new Request(`https://${apnsHost(env)}/3/device/${apnsToken.toLowerCase()}`, {
    method: "POST",
    headers,
    body: JSON.stringify(body),
  });
}

export interface PushResult {
  status: number;
  reason?: string;
}

export async function sendPush(
  env: Env,
  apnsToken: string,
  payloadB64: string,
  room: string,
  timeoutMs = APNS_TIMEOUT_MS,
  collapse?: string,
): Promise<PushResult> {
  const jwt = await providerToken(env);
  const res = await fetch(buildApnsRequest(env, apnsToken, payloadB64, jwt, room, collapse), {
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (res.status === 200) return { status: 200 };
  let reason: string | undefined;
  try {
    const j = (await res.json()) as { reason?: unknown };
    if (typeof j.reason === "string" && /^[A-Za-z]{1,64}$/.test(j.reason)) reason = j.reason;
  } catch {
    // No JSON body.
  }
  if (res.status === 403 && reason === "ExpiredProviderToken") resetJwtCache();
  return { status: res.status, reason };
}
