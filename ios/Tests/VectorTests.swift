import CryptoKit
import Foundation
import Testing
@testable import TerminatorRemote

/// Shared vectors from `crates/relay-proto/testdata/vectors.json` (made by the Rust core,
/// also read by the relay Worker tests).
private enum Vectors {
    private final class Marker {}

    static let json: [String: Any] = {
        let bundled = Bundle(for: Marker.self).url(forResource: "vectors", withExtension: "json")
        let source = URL(fileURLWithPath: #filePath).resolvingSymlinksInPath()
            .deletingLastPathComponent()
            .appendingPathComponent("../../crates/relay-proto/testdata/vectors.json")
        let data = (bundled.flatMap { try? Data(contentsOf: $0) }) ?? (try? Data(contentsOf: source)) ?? Data()
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    }()

    static func text(_ key: String) -> String {
        json[key] as? String ?? ""
    }

    static func bytes(_ key: String) -> Data {
        Base64URL.decode(text(key)) ?? Data()
    }

    static func cases(_ key: String) -> [[String: Any]] {
        (json["cases"] as? [String: Any])?[key] as? [[String: Any]] ?? []
    }

    static func key(_ who: String, _ field: String) -> String {
        (json[who] as? [String: Any])?[field] as? String ?? ""
    }
}

private func b64(_ value: Any?) -> Data {
    (value as? String).flatMap(Base64URL.decode) ?? Data([0xFF])
}

struct VectorTests {
    @Test func vectorsAreLoaded() {
        #expect(!Vectors.json.isEmpty)
        #expect(Vectors.cases("signatures").count >= 5)
    }

    @Test func roomIdsMatch() {
        let cases = Vectors.cases("room_ids")
        #expect(!cases.isEmpty)
        for c in cases {
            #expect(RelayContext.shortId(publicKey: b64(c["pub"])) == c["room_id"] as? String)
        }
        #expect(RelayContext.shortId(publicKey: Base64URL.decode(Vectors.key("device", "pub")) ?? Data()) == Vectors.key("device", "id"))
    }

    @Test func contextBytesMatch() {
        let cases = Vectors.cases("ctx")
        #expect(!cases.isEmpty)
        for c in cases {
            let label = c["label"] as? String ?? ""
            let room = c["room_id"] as? String ?? ""
            let out = RelayContext.bytes(label, roomId: room, b64(c["bytes"]))
            #expect(Base64URL.encode(out) == c["out"] as? String, "ctx \(label)")
        }
    }

    @Test func signaturesVerifyLikeTheRustCore() throws {
        for c in Vectors.cases("signatures") {
            let message: Data
            if let msg = c["msg"] {
                message = b64(msg)
            } else {
                message = RelayContext.bytes(c["label"] as? String ?? "", roomId: c["room_id"] as? String ?? "", b64(c["bytes"]))
            }
            let key = try P256.Signing.PublicKey(compressedRepresentation: b64(c["pub"]))
            let signature = try P256.Signing.ECDSASignature(rawRepresentation: b64(c["sig"]))
            let expected = c["valid"] as? Bool ?? true
            #expect(key.isValidSignature(signature, for: message) == expected, "\(c)")
        }
    }

    @Test func pairingLinkTokenSasAndMacMatch() throws {
        let link = try PairingLink(parsing: Vectors.text("pairing_url"))
        let room = Vectors.key("daemon", "id")
        #expect(link.roomId == room)
        #expect(link.relayURL.absoluteString == "wss://relay.example.com")
        #expect(link.secret == Vectors.bytes("pairing_secret"))
        #expect(Base64URL.encode(link.daemonFingerprint) == Vectors.key("daemon", "fingerprint"))
        #expect(link.pairingToken == Vectors.bytes("pairing_token"))
        let hash = Vectors.bytes("handshake_hash")
        #expect(SAS.code(roomId: room, handshakeHash: hash) == Vectors.text("sas"))
        let mac = HMAC<SHA256>.authenticationCode(
            for: RelayContext.bytes("pair", roomId: room, hash),
            using: SymmetricKey(data: link.secret)
        )
        #expect(Data(mac) == Vectors.bytes("mac"))
    }

    @Test func daemonBindVerifies() throws {
        let bind = try #require(try JSONSerialization.jsonObject(with: Data(Vectors.text("daemon_bind").utf8)) as? [String: String])
        let pub = b64(bind["pub"])
        let room = Vectors.key("daemon", "id")
        #expect(RelayContext.shortId(publicKey: pub) == room)
        #expect(Data(SHA256.hash(data: pub)) == Base64URL.decode(Vectors.key("daemon", "fingerprint")))
        let key = try P256.Signing.PublicKey(compressedRepresentation: pub)
        let signature = try P256.Signing.ECDSASignature(rawRepresentation: b64(bind["sig"]))
        #expect(key.isValidSignature(signature, for: RelayContext.bytes("bind", roomId: room, Vectors.bytes("handshake_hash"))))
    }

    @Test func pushPayloadOpens() throws {
        let opened = try PushCrypto.open(
            payload: Vectors.bytes("push_payload"),
            pushKey: Vectors.bytes("push_key"),
            roomId: Vectors.key("daemon", "id"),
            deviceId: Vectors.key("device", "id")
        )
        #expect(opened.seq == 7)
        #expect(opened.alert == PushAlert(title: "Agent waiting", body: nil, notice: "n-1"))
    }

    @Test func deviceHelloHasTheSameShape() throws {
        let theirs = try JSONSerialization.jsonObject(with: Data(Vectors.text("hello_device").utf8)) as? [String: String]
        let ours = try Hello.device(
            publicKey: Base64URL.decode(Vectors.key("device", "pub")) ?? Data(),
            signature: b64(theirs?["sig"])
        )
        #expect(try JSONSerialization.jsonObject(with: Data(ours.utf8)) as? [String: String] == theirs)
    }

    @Test func terminalOpenAuthAndFramesMatchTheRustCore() throws {
        let room = Vectors.key("daemon", "id")
        let message = OpenAuthMessage.bytes(
            roomId: room, handshakeHash: Vectors.bytes("handshake_hash"),
            kind: "term", session: "s-1", mode: "control", openCtr: 1
        )
        #expect(hex(message) == Vectors.text("term_open_hex"))
        let key = try P256.Signing.PublicKey(compressedRepresentation: Base64URL.decode(Vectors.key("device", "pub")) ?? Data())
        let signature = try P256.Signing.ECDSASignature(rawRepresentation: Vectors.bytes("term_open_sig"))
        #expect(key.isValidSignature(signature, for: message))
        let frame = TermOutputFrame(stream: 3, off: 10, flags: 1, bytes: Data("hi".utf8))
        #expect(hex(frame.encode()) == Vectors.text("term_output_hex"))
        #expect(try TermOutputFrame.decode(frame.encode()) == frame)
        let input = try TermInputFrame.encode(stream: 3, seq: 2, bytes: Data("ls\r".utf8))
        #expect(hex(input) == Vectors.text("term_input_hex"))
    }

    @Test func fullPermissionDetailsMatchTheRustCore() throws {
        let fields = try JSONSerialization.data(withJSONObject: Vectors.json["permission_fields"] ?? [])
        // Through the answer's own decoder: the value the screen shows.
        let reply = Data(#"{"id":1,"ok":true,"details":{"tool":"Edit","event_seq":7,"fields":"#.utf8) + fields + Data("}}".utf8)
        let details = try RPCChannel.decodeDetails(reply)
        #expect(details.fields.count == 3 && details.isShowable)
        let hash = PermissionDetailsMessage.hash(details)
        #expect(Base64URL.encode(hash) == Vectors.text("permission_details"))
        let room = Vectors.key("daemon", "id")
        let message = PermissionDetailsMessage.bytes(
            roomId: room, handshakeHash: Vectors.bytes("handshake_hash"),
            shown: ShownPrompt(notice: "n-1", details: details)
        )
        #expect(hex(message) == Vectors.text("permission_details_hex"))
        let key = try P256.Signing.PublicKey(compressedRepresentation: Base64URL.decode(Vectors.key("device", "pub")) ?? Data())
        let signature = try P256.Signing.ECDSASignature(rawRepresentation: Vectors.bytes("permission_details_sig"))
        #expect(key.isValidSignature(signature, for: message))
        // The plain Allow signs other bytes.
        #expect(!key.isValidSignature(signature, for: PermissionAuthMessage.bytes(
            roomId: room, handshakeHash: Vectors.bytes("handshake_hash"), notice: "n-1", eventSeq: 7, allow: true
        )))
    }

    private func hex(_ data: Data) -> String {
        data.map { String(format: "%02x", $0) }.joined()
    }
}
