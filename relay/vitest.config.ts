import { generateKeyPairSync } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { cloudflareTest } from "@cloudflare/vitest-plugin";
import { defineConfig } from "vitest/config";

// Shared protocol vectors from the Rust crate, when that crate has made them.
const vectorsPath = fileURLToPath(
  new URL("../crates/relay-proto/testdata/vectors.json", import.meta.url),
);
const vectors = existsSync(vectorsPath) ? readFileSync(vectorsPath, "utf8") : "";

// A throwaway APNs signing key for tests only; never a real account key.
const apnsKey = generateKeyPairSync("ec", { namedCurve: "P-256" });

export default defineConfig({
  plugins: [
    cloudflareTest({
      wrangler: { configPath: "./wrangler.toml" },
      miniflare: {
        bindings: {
          APNS_KEY_P8: apnsKey.privateKey.export({ format: "pem", type: "pkcs8" }).toString(),
          APNS_KEY_ID: "TESTKEYID1",
          APNS_TEAM_ID: "TESTTEAM01",
          APNS_TOPIC: "com.example.terminator",
          APNS_SANDBOX: "0",
          TEST_APNS_PUB_JWK: JSON.stringify(apnsKey.publicKey.export({ format: "jwk" })),
          TEST_VECTORS: vectors,
        },
      },
    }),
  ],
});
