import type { Env } from "./env";
import { MINUTE_MS } from "./limiter";
import {
  clientRateLimitKey,
  networkKey,
  roomFromPath,
  SOCKETS_PER_IP_PER_MIN,
  SOCKETS_PER_NET_PER_MIN,
} from "./protocol";

export { IpLimiter } from "./limiter";
export { Room } from "./room";
export type { Env } from "./env";

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (!url.pathname.startsWith("/v1/rooms/")) return new Response("not found", { status: 404 });
    const room = roomFromPath(url.pathname);
    if (!room) return new Response("bad room id", { status: 400 });
    if (request.method !== "GET") return new Response("method not allowed", { status: 405 });
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response("expected websocket", { status: 426 });
    }
    const ip = clientRateLimitKey(request.headers.get("CF-Connecting-IP"));
    if (!ip) return new Response("missing client ip", { status: 400 });
    const limiter = env.IP_LIMITER.get(env.IP_LIMITER.idFromName(ip));
    if (!(await limiter.hit("sock", SOCKETS_PER_IP_PER_MIN, MINUTE_MS))) {
      return new Response("rate_limited", { status: 429 });
    }
    // Counted after the /64 limit, so one /64 adds at most its own 20 here.
    const net = networkKey(ip);
    if (net !== ip) {
      const wide = env.IP_LIMITER.get(env.IP_LIMITER.idFromName(net));
      if (!(await wide.hit("sock", SOCKETS_PER_NET_PER_MIN, MINUTE_MS))) {
        return new Response("rate_limited", { status: 429 });
      }
    }
    return env.ROOM.get(env.ROOM.idFromName(room)).fetch(request);
  },
} satisfies ExportedHandler<Env>;
