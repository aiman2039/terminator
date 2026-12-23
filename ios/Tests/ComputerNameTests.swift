import Foundation
import Testing
@testable import TerminatorRemote

private final class NameMemoryStore: SecretStore {
    var items: [String: Data] = [:]

    func read(_ account: String) -> Data? { items[account] }
    func write(_ data: Data, account: String) throws { items[account] = data }
    @discardableResult func delete(_ account: String) -> Bool { items[account] = nil; return true }
}

private struct NameRelayEngine: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        throw RelayEngineError.coreNotLinked
    }
}

private let room = "AAAAAAAAAAAAAAAAAAAAAA"

@MainActor
private func namedHost(_ shared: NameMemoryStore) throws -> HostClient {
    let pairing = Pairing(
        relayURL: URL(string: "wss://relay.example.com")!, roomId: room,
        daemonFingerprint: Data(count: 32), deviceId: "device", deviceName: "iPhone",
        keyBlob: Data([1]), pairedAt: Date(timeIntervalSince1970: 0)
    )
    let store = HostStore(keychain: NameMemoryStore(), push: PushSecretsStore(store: shared))
    return HostClient(pairing: pairing, engine: NameRelayEngine(), store: store)
}

struct ComputerNameTests {
    @Test func cleansControlAndBidiCharactersAndLimitsTheLength() {
        #expect(ComputerName.clean("  Studio Mac \n") == "Studio Mac")
        #expect(ComputerName.clean("Stu\u{202E}dio\u{0007}\u{2028} Mac\u{2066}") == "Studio Mac")
        #expect(ComputerName.clean(" \u{200F}\t ") == nil)
        #expect(ComputerName.clean("") == nil)
        #expect(ComputerName.clean(String(repeating: "a", count: 90))?.count == ComputerName.maxLength)
        let heavy = "e" + String(repeating: "\u{0301}", count: 5000)
        #expect((ComputerName.clean("Mac" + heavy) ?? "").utf8.count <= ComputerName.maxBytes)
    }

    @MainActor
    @Test func aNameStaysOnThisIphoneAndFallsBackToTheRoomName() async throws {
        let shared = NameMemoryStore()
        let host = try namedHost(shared)
        #expect(host.name == "Computer AAAAAA")
        try host.rename(" Studio Mac ")
        #expect(host.name == "Studio Mac")
        #expect(PushSecretsStore(store: shared).name(roomId: room) == "Studio Mac", "the extension reads it")
        #expect(try namedHost(shared).name == "Studio Mac", "kept after a restart")
        try host.rename("  ")
        #expect(host.name == "Computer AAAAAA")
        try host.rename("Work laptop")
        await host.forget()
        #expect(shared.items[PushSecretsStore.nameAccount(room)] == nil, "Forget removes the name")
    }
}

@MainActor
struct OpenableSessionTests {
    @Test func openChatNeedsASessionThatTheComputerLists() throws {
        let host = try namedHost(NameMemoryStore())
        func item(_ session: String) -> Notice {
            Notice(
                id: "n", agent: "claude", project: "web", state: "waiting_input", createdMs: 1,
                text: nil, session: session
            )
        }
        host.setNoticesForTesting([], capabilities: [TermCapability.terminal])
        #expect(host.openableSession(item("s1")) == nil, "no session list yet")
        for (scope, opens) in [("view", true), ("control", true), ("notices", false)] {
            let info = #"{"projects":[],"scope":"\#(scope)","sessions":[{"id":"s1","project":"p","label":"web","kind":"agent","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":true}]}"#
            host.hostsInfo = try JSONDecoder().decode(HostsInfo.self, from: Data(info.utf8))
            #expect((host.openableSession(item("s1")) == "s1") == opens, "\(scope)")
            #expect(host.openableSession(item("web")) == nil, "a label of an older computer")
        }
    }
}

@MainActor
struct ChatDraftTests {
    private func turn(_ index: UInt64) throws -> ChatTurn {
        try JSONDecoder().decode(ChatTurn.self, from: Data(#"{"index":\#(index),"role":"user","text":"t"}"#.utf8))
    }

    @Test func aDraftIsKeptPerSessionAndForgottenWithTheComputer() async throws {
        let host = try namedHost(NameMemoryStore())
        host.chatDraft(session: "s1").text = "Use SQLite"
        #expect(host.chatDraft(session: "s1").text == "Use SQLite")
        #expect(host.chatDraft(session: "s2").text.isEmpty)
        host.disconnect()
        #expect(host.chatDraft(session: "s1").text == "Use SQLite", "the background keeps it")
        let old = host.chatDraft(session: "s1")
        await host.forget()
        #expect(old.text.isEmpty && host.chatDraft(session: "s1").text.isEmpty)
    }

    @Test func onlyASuccessfulSendClearsTheDraft() async throws {
        let draft = ChatDraft()
        draft.text = "hello"
        await #expect(throws: RPCError.self) { try await draft.send { _ in throw RPCError.closed } }
        #expect(draft.text == "hello" && !draft.sending)
        try await draft.send { _ in
            #expect(draft.sending)
            draft.text = "hello, more"
        }
        #expect(draft.text == "hello, more", "text typed during the send stays")
        var sent = ""
        try await draft.send { sent = $0 }
        #expect(sent == "hello, more" && draft.text.isEmpty)
    }

    @Test func askAgentTextGoesBelowTheDraft() {
        let draft = ChatDraft()
        draft.add("prompt")
        #expect(draft.text == "prompt")
        draft.add("second")
        #expect(draft.text == "prompt\nsecond")
    }

    @Test func thePaneSwitchReturnsToTheTurnBeingRead() throws {
        let draft = ChatDraft()
        let turns = try [turn(1), turn(2), turn(3), turn(4)]
        draft.turnShown(1); draft.turnShown(2); draft.turnShown(3)
        draft.turnHidden(1)
        draft.scrolled(nearBottom: false)
        draft.hidden()
        // The first layout after the return starts at the top.
        draft.scrolled(nearBottom: false)
        #expect(draft.returnTurn(in: turns) == 2)
        #expect(draft.returnTurn(in: turns) == nil, "given once")
        draft.scrolled(nearBottom: true)
        draft.hidden()
        #expect(draft.returnTurn(in: turns) == nil, "the newest turn is followed")

        var follow = ChatFollowState()
        follow.returned(turns: turns)
        #expect(!follow.isNearBottom)
        #expect(!follow.update(turns: turns + [try turn(5)], countUnread: true), "no jump to the newest turn")
        #expect(follow.unread == 1)
    }
}
