import type { Env as RelayEnv } from "../src/env";

declare global {
  namespace Cloudflare {
    interface Env extends RelayEnv {
      TEST_APNS_PUB_JWK: string;
      TEST_VECTORS: string;
    }
  }
}
