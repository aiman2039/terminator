import Foundation
import Testing
@testable import TerminatorRemote

struct ReplyTextTests {
    @Test func removesControlCharactersAndLineBreaks() {
        #expect(ReplyText.sanitize("a\nb\tc\u{1B}[0m\u{7F}d\u{2028}e\u{2029}f") == "abc[0mdef")
        #expect(ReplyText.sanitize("a\u{202E}b\u{2066}c\u{200F}d") == "abcd")
    }

    @Test func keepsOrdinaryUnicode() {
        #expect(ReplyText.sanitize("héllo 👋 שלום") == "héllo 👋 שלום")
    }

    @Test func truncatesTo2KiBOnACharacterBoundary() {
        let text = String(repeating: "é", count: 1500)
        let clean = ReplyText.sanitize(text)
        #expect(clean.utf8.count == 2048)
        #expect(ReplyText.sanitize(String(repeating: "👋", count: 600)).utf8.count == 2048)
        #expect(ReplyText.sanitize("a" + String(repeating: "👋", count: 600)).utf8.count == 2045)
    }
}

struct PushCryptoTests {
    private let key = Data(repeating: 9, count: 32)
    private let alert = PushAlert(title: "claude", body: "Waiting for input", notice: "n7")

    @Test func opensWhatTheDaemonSeals() throws {
        let payload = try PushCrypto.seal(alert, seq: 42, pushKey: key, roomId: "room", deviceId: "dev")
        let opened = try PushCrypto.open(payload: payload, pushKey: key, roomId: "room", deviceId: "dev")
        #expect(opened.seq == 42)
        #expect(opened.alert == alert)
    }

    @Test func refusesOtherDeviceOrKey() throws {
        let payload = try PushCrypto.seal(alert, seq: 1, pushKey: key, roomId: "room", deviceId: "dev")
        #expect(throws: (any Error).self) { try PushCrypto.open(payload: payload, pushKey: key, roomId: "room", deviceId: "other") }
        #expect(throws: (any Error).self) {
            try PushCrypto.open(payload: payload, pushKey: Data(repeating: 1, count: 32), roomId: "room", deviceId: "dev")
        }
        #expect(throws: PushCrypto.Failure.tooShort) { try PushCrypto.open(payload: Data(count: 10), pushKey: key, roomId: "room", deviceId: "dev") }
    }

    @Test func replayWindowRejectsSeenOldAndZeroSeq() {
        var window = ReplayWindow()
        let results = [0, 5, 5, 3, 500, 6, 500, 499].map { window.accept($0) }
        #expect(results == [false, true, false, true, true, false, false, true])
    }
}

struct BackoffTests {
    @Test func doublesUpToTheCapAndResets() {
        var backoff = Backoff()
        #expect(backoff.next(jitter: 0) == 1)
        #expect(backoff.next(jitter: 0) == 2)
        #expect(backoff.next(jitter: 0) == 4)
        for _ in 0..<20 { _ = backoff.next(jitter: 0) }
        #expect(backoff.next(jitter: 0) == 60)
        #expect(backoff.next(jitter: 1) == 75)
        backoff.reset()
        #expect(backoff.next(jitter: 0) == 1)
    }
}
