import Foundation
import Testing
@testable import TerminatorRemote

struct SessionActivityTests {
    private func hosts(_ text: String) throws -> HostsInfo {
        try #require(try TermMessage.decode(Data(text.utf8)).hosts)
    }

    @Test func activityUpdatedAtAndDoneTodayDecode() throws {
        let info = try hosts(#"{"id":1,"ok":true,"hosts":{"projects":[],"sessions":[{"id":"s","project":"p","label":"zsh","kind":"agent","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":false,"activity":"Running tests","updated_at":1750000000}],"scope":"view","done_today":4}}"#)
        #expect(info.doneToday == 4)
        let session = try #require(info.sessions.first)
        #expect(session.activity == "Running tests")
        #expect(session.updatedAt == 1_750_000_000)
        let now = Date(timeIntervalSince1970: 1_750_000_000 + 240)
        #expect(session.updatedAgo(now: now) == "4 min")
        #expect(session.withAgentState("running").activity == "Running tests")
        #expect(session.withAgentState("running").updatedAt == 1_750_000_000)
    }

    @Test func olderDaemonsWithoutTheFieldsStillDecode() throws {
        let info = try hosts(#"{"id":1,"ok":true,"hosts":{"projects":[],"sessions":[{"id":"s","project":"p","label":"zsh","kind":"shell","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":false}],"scope":"view"}}"#)
        #expect(info.doneToday == nil)
        let session = try #require(info.sessions.first)
        #expect(session.activity == nil)
        #expect(session.updatedAt == nil)
        #expect(session.updatedAgo() == nil)
    }
}
