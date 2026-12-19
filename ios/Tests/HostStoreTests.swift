import Foundation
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

    @Test func blockKeepsThePairingAndDropsItsPushSecrets() throws {
        let shared = MemoryStore()
        let push = PushSecretsStore(store: shared)
        let store = HostStore(keychain: MemoryStore(), push: push)
        var paired = pairing("roomA")
        try store.save(paired, pushKey: Data(repeating: 7, count: 32))
        paired.blocked = .revoked
        try store.block(paired)
        #expect(store.load("roomA")?.blocked == .revoked)
        #expect(push.load(roomId: "roomA") == nil)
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
}
