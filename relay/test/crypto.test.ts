import { env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { b64urlDecode, b64urlEncode } from "../src/b64";
import { compressP256, ctx, decompressP256, idFromPub, verifyP256 } from "../src/crypto";
import { isRoomId } from "../src/protocol";
import { newKey, sign } from "./helpers";

const hex = (b: Uint8Array) => [...b].map((x) => x.toString(16).padStart(2, "0")).join("");

describe("crypto", () => {
  it("decompresses keys made by WebCrypto", async () => {
    for (let i = 0; i < 20; i++) {
      const k = await newKey();
      const raw = new Uint8Array((await crypto.subtle.exportKey("raw", k.kp.publicKey)) as ArrayBuffer);
      expect(hex(decompressP256(compressP256(raw))!)).toBe(hex(raw));
    }
  });

  it("refuses a point not on the curve", () => {
    const bad = new Uint8Array(33);
    bad[0] = 2;
    bad.fill(0xff, 1);
    expect(decompressP256(bad)).toBeNull();
    expect(decompressP256(new Uint8Array(65))).toBeNull();
  });

  it("ctx is label 0 room 0 bytes", () => {
    const out = ctx("auth", "ROOM", new Uint8Array([1, 2]));
    expect(new TextDecoder().decode(out.subarray(0, 24))).toBe("terminator-relay/v1/auth");
    expect([...out.subarray(24)]).toEqual([0, 82, 79, 79, 77, 0, 1, 2]);
  });

  it("verifies raw r||s signatures and the room id is 22 chars", async () => {
    const k = await newKey();
    const msg = ctx("auth", k.id, new Uint8Array(32));
    const sig = await sign(k, msg);
    expect(await verifyP256(k.pub, sig, msg)).toBe(true);
    sig[5] ^= 1;
    expect(await verifyP256(k.pub, sig, msg)).toBe(false);
    expect(k.id).toHaveLength(22);
    expect(isRoomId(k.id)).toBe(true);
  });

  it("base64url decode is strict", () => {
    expect(b64urlDecode("AA==")).toBeNull();
    expect(b64urlDecode("A+/A")).toBeNull();
    expect(b64urlDecode("AB")).toBeNull(); // non-zero padding bits
    expect(b64urlEncode(b64urlDecode("_-8")!)).toBe("_-8");
  });
});

// Vectors from crates/relay-proto/testdata/vectors.json (Rust), passed in by vitest.config.ts.
// Any object in the file is used when it has one of these shapes:
//   {pub, room_id}                                  room_id = id(pub)
//   {label, room_id, bytes|data, ctx|out|expected}  ctx() output
//   {pub, sig, msg|message} or {pub, sig, label, room_id, bytes|data}
//                                                    signature check, `valid` (default true)
type Obj = Record<string, unknown>;

function walk(v: unknown, out: Obj[]): void {
  if (Array.isArray(v)) v.forEach((x) => walk(x, out));
  else if (v && typeof v === "object") {
    out.push(v as Obj);
    Object.values(v).forEach((x) => walk(x, out));
  }
}

const str = (o: Obj, ...keys: string[]) => {
  for (const k of keys) if (typeof o[k] === "string") return o[k] as string;
  return undefined;
};

describe.skipIf(!env.TEST_VECTORS)("shared vectors from relay-proto", () => {
  it("match this relay", async () => {
    const objs: Obj[] = [];
    walk(JSON.parse(env.TEST_VECTORS), objs);
    let checked = 0;
    for (const o of objs) {
      const pub = str(o, "pub", "public_key");
      const room = str(o, "room_id", "room");
      const label = str(o, "label");
      const bytes = str(o, "bytes", "data");
      const sig = str(o, "sig", "signature");
      if (pub && room && !label && !sig) {
        expect(await idFromPub(b64urlDecode(pub)!), JSON.stringify(o)).toBe(room);
        checked++;
      }
      if (label && room && bytes !== undefined) {
        const expected = str(o, "ctx", "out", "expected");
        if (expected !== undefined) {
          expect(b64urlEncode(ctx(label, room, b64urlDecode(bytes)!)), JSON.stringify(o)).toBe(expected);
          checked++;
        }
      }
      if (pub && sig) {
        const msgB64 = str(o, "msg", "message");
        const msg = msgB64 !== undefined
          ? b64urlDecode(msgB64)
          : label && room && bytes !== undefined
            ? ctx(label, room, b64urlDecode(bytes)!)
            : null;
        if (msg) {
          const valid = o.valid === undefined ? true : Boolean(o.valid);
          expect(await verifyP256(b64urlDecode(pub)!, b64urlDecode(sig)!, msg), JSON.stringify(o)).toBe(valid);
          checked++;
        }
      }
    }
    // A vectors file in a shape this test cannot read must not pass silently.
    expect(checked).toBeGreaterThan(0);
  });
});
