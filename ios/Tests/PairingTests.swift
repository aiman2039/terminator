import Foundation
import Testing
@testable import TerminatorRemote

private let room = "AAAAAAAAAAAAAAAAAAAAAA"
private let secret = Base64URL.encode(Data(repeating: 1, count: 32))
/// The room id is the first 16 bytes of the fingerprint (`room` is 16 zero bytes).
private let fpBytes = Data(repeating: 0, count: 16) + Data(repeating: 2, count: 16)
private let fp = Base64URL.encode(fpBytes)

private func link(relay: String = "wss://relay.example.com", room: String = room, s: String = secret) -> String {
    "terminator://pair?r=\(relay)&room=\(room)&s=\(s)&fp=\(fp)"
}

struct PairingLinkTests {
    @Test func parsesAValidLink() throws {
        let parsed = try PairingLink(parsing: link())
        #expect(parsed.relayURL.absoluteString == "wss://relay.example.com")
        #expect(parsed.roomId == room)
        #expect(parsed.secret == Data(repeating: 1, count: 32))
        #expect(parsed.daemonFingerprint == fpBytes)
        #expect(parsed.socketURL.absoluteString == "wss://relay.example.com/v1/rooms/\(room)/ws")
    }

    @Test func httpsRelayBecomesWss() throws {
        let parsed = try PairingLink(parsing: link(relay: "https://relay.example.com/"))
        #expect(parsed.relayURL.absoluteString == "wss://relay.example.com")
    }

    @Test func refusesPlainTextRelays() {
        #expect(throws: PairingLink.Failure.invalid("r")) { try PairingLink(parsing: link(relay: "http://relay.example.com")) }
        #expect(throws: PairingLink.Failure.invalid("r")) { try PairingLink(parsing: link(relay: "ws://relay.example.com")) }
    }

    @Test func refusesBadValues() {
        #expect(throws: PairingLink.Failure.notPairingLink) { try PairingLink(parsing: "https://example.com/pair") }
        #expect(throws: PairingLink.Failure.invalid("room")) { try PairingLink(parsing: link(room: "short")) }
        #expect(throws: PairingLink.Failure.invalid("s")) { try PairingLink(parsing: link(s: "AQID")) }
        // A room that is not the start of the fingerprint.
        #expect(throws: PairingLink.Failure.invalid("room")) { try PairingLink(parsing: link(room: "AQAAAAAAAAAAAAAAAAAAAA")) }
        #expect(throws: PairingLink.Failure.missing("fp")) {
            try PairingLink(parsing: "terminator://pair?r=wss://a.b&room=\(room)&s=\(secret)")
        }
    }

    @Test func pairingTokenIsHmacOfToken() throws {
        let token = try PairingLink(parsing: link()).pairingToken
        let hex = token.map { String(format: "%02x", $0) }.joined()
        #expect(hex == "7336d6f315396e06aa5824a0f33d14c2ea080e376422338577beb33d2e2928b3")
    }
}

struct SASTests {
    @Test func matchesTheSpecVector() {
        #expect(SAS.code(roomId: room, handshakeHash: Data(0..<32)) == "416822")
    }

    @Test func isAlwaysSixDigits() {
        for byte in UInt8(0)..<50 {
            let code = SAS.code(roomId: room, handshakeHash: Data(repeating: byte, count: 32))
            let digits = code.allSatisfy { $0.isASCII && $0.isNumber }
            #expect(code.count == 6 && digits)
        }
    }
}

struct Base64URLTests {
    @Test func roundTrips() {
        for count in 0..<40 {
            let data = Data((0..<count).map { UInt8(truncatingIfNeeded: $0 * 37 + 250) })
            #expect(Base64URL.decode(Base64URL.encode(data)) == data)
        }
    }

    @Test func refusesPaddingAndStandardAlphabet() {
        #expect(Base64URL.decode("AQ==") == nil)
        #expect(Base64URL.decode("a+b/") == nil)
        #expect(Base64URL.decode("A") == nil)
    }
}

struct RelayContextTests {
    @Test func layoutIsLabelRoomAndBytes() {
        let bytes = RelayContext.bytes("auth", roomId: "R", Data([9]))
        #expect(bytes == Data("terminator-relay/v1/auth".utf8) + Data([0]) + Data("R".utf8) + Data([0, 9]))
    }

    @Test func shortIdIs22Characters() {
        #expect(RelayContext.shortId(publicKey: Data(repeating: 3, count: 33)).count == 22)
    }
}
