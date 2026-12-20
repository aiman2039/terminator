import Foundation
import Security
import Testing
@testable import TerminatorRemote

/// Secrets in memory, like the keychain.
private final class MemoryStore: SecretStore {
    var items: [String: Data] = [:]

    func read(_ account: String) -> Data? { items[account] }
    func write(_ data: Data, account: String) throws { items[account] = data }
    @discardableResult func delete(_ account: String) -> Bool { items[account] = nil; return true }
}

private func pairing(_ room: String) -> Pairing {
    Pairing(
        relayURL: URL(string: "wss://relay.example.com")!,
        roomId: room,
        daemonFingerprint: Data(repeating: 1, count: 32),
        deviceId: "dev-" + room,
        deviceName: "iPhone",
        keyBlob: Data([1, 2, 3]),
        pairedAt: Date(timeIntervalSince1970: 0)
    )
}

struct HostStoreTests {
    @Test func eachComputerHasItsOwnPairingAndPushSecrets() throws {
        let app = MemoryStore()
        let shared = MemoryStore()
        let push = PushSecretsStore(store: shared)
        let store = HostStore(keychain: app, push: push)
        try store.save(pairing("roomA"), pushKey: Data(repeating: 7, count: 32))
        try store.save(pairing("roomB"), pushKey: Data(repeating: 8, count: 32))
        #expect(store.loadAll().map(\.roomId) == ["roomA", "roomB"])
        #expect(push.rooms() == ["roomA", "roomB"])
        #expect(push.load(roomId: "roomB")?.pushKey == Data(repeating: 8, count: 32))
        store.forget("roomA")
        #expect(store.loadAll().map(\.roomId) == ["roomB"])
        #expect(push.load(roomId: "roomA") == nil)
        #expect(push.rooms() == ["roomB"])
    }

    @Test func aBlockSavedByAnOlderVersionStillLoads() throws {
        let keychain = MemoryStore()
        let store = HostStore(keychain: keychain, push: PushSecretsStore(store: MemoryStore()))
        var paired = pairing("roomA")
        try store.save(paired, pushKey: Data(repeating: 7, count: 32))
        paired.blocked = .daemonKeyChanged
        try store.save(paired, pushKey: Data(repeating: 7, count: 32))
        #expect(store.load("roomA")?.blocked == .daemonKeyChanged)
    }

    @Test func theOldSinglePairingMovesToItsRoom() throws {
        let app = MemoryStore()
        let shared = MemoryStore()
        app.items[HostStore.legacyAccount] = try JSONEncoder().encode(pairing("old"))
        let secrets = PushSecrets(roomId: "old", deviceId: "dev-old", pushKey: Data(repeating: 9, count: 32))
        shared.items[PushSecretsStore.legacyAccount] = try JSONEncoder().encode(secrets)
        let push = PushSecretsStore(store: shared)
        #expect(push.load(roomId: "old") == secrets, "the extension reads the old item before migration")
        let store = HostStore(keychain: app, push: push)
        #expect(store.loadAll().map(\.roomId) == ["old"])
        #expect(app.items[HostStore.legacyAccount] == nil)
        #expect(shared.items[PushSecretsStore.legacyAccount] == nil)
        #expect(push.load(roomId: "old") == secrets)
        #expect(push.rooms() == ["old"])
    }

    @Test func pushRoutingPicksTheComputerByRoom() {
        #expect(PushRouting.roomId(userInfo: ["r": "B"], known: ["A", "B"]) == "B")
        #expect(PushRouting.roomId(userInfo: ["r": "C"], known: ["A", "B"]) == nil)
        #expect(PushRouting.roomId(userInfo: [:], known: ["A"]) == "A", "an older relay sends no r")
        #expect(PushRouting.roomId(userInfo: [:], known: ["A", "B"]) == nil)
    }

    @Test func undecryptedPushShowsOnlyLocalTextAndAKnownRoom() {
        // Everything here is composed by the relay.
        let relay: [AnyHashable: Any] = [
            "r": "B", "notice": "n-evil", "c": "payload",
            "aps": ["alert": ["title": "Your bank", "body": "Call 555"]],
        ]
        let content = PushFallback.content(userInfo: relay, known: ["A", "B"])
        #expect(content.title == "Terminator")
        #expect(content.body == "New notice")
        #expect(content.subtitle.isEmpty)
        #expect(content.userInfo.count == 1)
        #expect(content.userInfo["r"] as? String == "B")
        #expect(NoticeTap(userInfo: content.userInfo) == nil, "no relay notice id reaches tap routing")

        let unknown = PushFallback.content(userInfo: ["r": "Z", "notice": "n"], known: ["A", "B"])
        #expect(unknown.userInfo.isEmpty)
        #expect(unknown.title == "Terminator")
    }
}

private final class RecordingLock: PushLock {
    private let inner = ThreadPushLock()
    private(set) var calls = 0

    func withLock<T>(_ body: () throws -> T) throws -> T {
        calls += 1
        return try inner.withLock(body)
    }
}

struct PushLockAndAccessibilityTests {
    @Test func everyPushSecretMutationTakesTheCrossProcessLock() throws {
        let memory = MemoryStore()
        let lock = RecordingLock()
        let store = PushSecretsStore(store: memory, lock: lock)
        try store.save(PushSecrets(roomId: "r", deviceId: "d", pushKey: Data(repeating: 3, count: 32)))
        _ = try store.update(roomId: "r") { $0.replay.accept(1) }
        store.delete(roomId: "r")
        store.migrateLegacy()
        #expect(lock.calls >= 4)
    }

    @Test func pushUpdateIsAtomicAndRejectsReplay() throws {
        let memory = MemoryStore()
        let store = PushSecretsStore(store: memory)
        let initial = PushSecrets(roomId: "r", deviceId: "d", pushKey: Data(repeating: 4, count: 32))
        try store.save(initial)
        let first = try store.update(roomId: "r") { secrets in
            secrets.replay.accept(1)
        }
        #expect(first?.replay.highest == 1)
        let replay = try store.update(roomId: "r") { secrets in
            secrets.replay.accept(1)
        }
        #expect(replay == nil)
        let next = try store.update(roomId: "r") { secrets in
            secrets.replay.accept(2)
        }
        #expect(next?.replay.highest == 2)
        #expect(store.load(roomId: "r")?.replay.highest == 2)
    }

    @Test func keychainAccessibilityClassesAreExplicit() {
        let pairing = KeychainStore(service: "s", accessGroup: nil, accessibility: KeychainAccessibility.pairing)
        let push = KeychainStore(service: "s", accessGroup: nil)
        #expect((pairing.accessibility as String) == (kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String))
        #expect((push.accessibility as String) == (kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String))
    }
}
