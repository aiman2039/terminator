import type { IpLimiter } from "./limiter";
import type { Room } from "./room";

export interface Env {
  ROOM: DurableObjectNamespace<Room>;
  IP_LIMITER: DurableObjectNamespace<IpLimiter>;
  /** Secrets (wrangler secret put). */
  APNS_KEY_P8?: string;
  APNS_KEY_ID?: string;
  APNS_TEAM_ID?: string;
  APNS_TOPIC?: string;
  /** Var: "1" or "true" sends to api.sandbox.push.apple.com. */
  APNS_SANDBOX?: string;
}
