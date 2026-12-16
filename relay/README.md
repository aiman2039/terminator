# Terminator phone relay

Cloudflare Worker with the `Room` Durable Object (one per daemon) and a small
`IpLimiter` Durable Object (one per client IP). Protocol: `docs/PHONE_RELAY.md`,
section "Relay wire". The relay passes opaque bytes; it never logs or stores
message content.

One deploy serves every user: each daemon makes its own room on first hello.

## Develop

```sh
npm ci
npm test            # vitest in the Workers runtime (local, no account)
npx tsc --noEmit
npx wrangler dev    # local relay at ws://localhost:8787/v1/rooms/ROOM_ID/ws
```

Tests read `../crates/relay-proto/testdata/vectors.json` when it exists.

## Deploy

1. `npx wrangler login`
2. In `wrangler.toml`, set `name` if you want, and set your domain in `routes`
   (for example `routes = [{ pattern = "relay.example.com", custom_domain = true }]`).
   Without a route the relay is at `https://terminator-relay.<account>.workers.dev`.
3. Set the APNs secrets (from the Apple Developer account: Keys → APNs key):

   ```sh
   npx wrangler secret put APNS_KEY_P8 < AuthKey_KEYID.p8   # the .p8 file content
   npx wrangler secret put APNS_KEY_ID                     # 10-char key id
   npx wrangler secret put APNS_TEAM_ID                    # 10-char team id
   npx wrangler secret put APNS_TOPIC                      # the app bundle id
   ```

4. For development builds of the app (APNs sandbox), set `APNS_SANDBOX = "1"`
   under `[vars]` in `wrangler.toml`. Release/TestFlight builds use `"0"`.
5. `npx wrangler deploy`
6. Put the relay URL (`wss://relay.example.com`) in Terminator's phone settings.

Without the APNs secrets the relay still works; push frames get
`{"t":"error","code":"push_failed","status":0}`.

## Behavior notes

- Socket limit per IP (20 per minute) answers the upgrade with HTTP 429.
- Rooms per IP (10 per day) answers the daemon hello with `rate_limited`.
- Data and control frames are limited per socket to 60 each per 10 s.
- `IpLimiter` keeps only counters, and deletes them at the end of the UTC day.
- A room is deleted 30 days after its last successful hello.
