import Foundation
import Testing
@testable import TerminatorRemote

private func edit(_ value: String = "one\n\ttwo", seq: UInt64 = 42) -> PromptDetails {
    PromptDetails(tool: "Edit", eventSeq: seq, fields: [
        PromptField(name: "file_path", value: "/tmp/a.txt"),
        PromptField(name: "old_string", value: value),
    ])
}

private func prompt(truncated: Bool = true, details: Bool = true, seq: UInt64 = 42) -> PermissionPrompt {
    PermissionPrompt(tool: "Edit", summary: "/tmp/a.txt", eventSeq: seq, truncated: truncated, details: details)
}

private func notice(_ permission: PermissionPrompt) -> Notice {
    Notice(
        id: "n1", agent: "claude", project: "web", state: "waiting_permission", createdMs: 1, text: nil,
        permission: permission
    )
}

struct PermissionDetailsMessageTests {
    @Test func theOfferNeedsTheCapabilityAndTheField() throws {
        let json = #"{"id":"n1","state":"waiting_permission","permission":{"tool":"Edit","summary":"a","event_seq":42,"truncated":true,"details":true}}"#
        let offered = try JSONDecoder().decode(Notice.self, from: Data(json.utf8))
        #expect(offered.permission?.details == true && offered.permission?.truncated == true)
        let both: Set<String> = [Capability.permissionReply, Capability.permissionDetails]
        #expect(PermissionGate.offersDetails(offered, capabilities: both))
        #expect(!PermissionGate.offersDetails(offered, capabilities: [Capability.permissionReply]))
        #expect(!PermissionGate.offersDetails(offered, capabilities: [Capability.permissionDetails]))
        #expect(!PermissionGate.offersDetails(notice(prompt(details: false)), capabilities: both))
    }

    @Test func theRequestAndTheAllowHaveTheWireShape() throws {
        func object(_ request: AppRequest) throws -> [String: AnyHashable]? {
            try JSONSerialization.jsonObject(with: request.json(id: 5)) as? [String: AnyHashable]
        }
        #expect(try object(.permissionDetails(notice: "n1", eventSeq: 42))
            == ["id": 5, "op": "permission_details", "notice": "n1", "event_seq": 42])
        #expect(try object(.allow(notice: "n1", eventSeq: 42, auth: "sig", details: "hash"))
            == ["id": 5, "op": "allow", "notice": "n1", "event_seq": 42, "auth": "sig", "details": "hash"])
        #expect(try object(.allow(notice: "n1", eventSeq: 42, auth: "sig"))?["details"] == nil)
    }

    @Test func theAnswerKeepsTheExactText() throws {
        let raw = #"{"id":1,"ok":true,"details":{"tool":"Edit","event_seq":42,"fields":[{"name":"new_string","value":"a\n\tb  e\u0301 **x** https://e.com"}]}}"#
        let details = try RPCChannel.decodeDetails(Data(raw.utf8))
        #expect(details.eventSeq == 42)
        // Bytes, not Swift equality: a decomposed accent stays decomposed.
        #expect(Array(details.fields[0].value.utf8) == Array("a\n\tb  e\u{0301} **x** https://e.com".utf8))
    }

    @Test func aBadAnswerFailsTheRequestAndNotTheSession() throws {
        for raw in [
            #"{"id":1,"ok":true}"#,
            #"{"id":1,"ok":true,"details":{"tool":"Edit","fields":[]}}"#,
            #"{"id":1,"ok":true,"details":"text"}"#,
        ] {
            #expect(throws: RPCError.refused("details")) { try RPCChannel.decodeDetails(Data(raw.utf8)) }
            #expect(throws: Never.self) { try IncomingMessage.decode(Data(raw.utf8)) }
        }
    }

    @Test func onlyATextThatShowsInFullIsAccepted() {
        #expect(edit().isShowable)
        #expect(edit("").isShowable, "an empty new text is a valid edit")
        for hidden in ["a\rb", "a\u{1b}[2K", "a\u{202e}b", "a\u{200b}", "a\u{2028}b", "a\u{0}"] {
            #expect(!edit(hidden).isShowable)
        }
        func one(_ value: String, name: String = "a", tool: String = "Edit") -> Bool {
            PromptDetails(tool: tool, eventSeq: 1, fields: [PromptField(name: name, value: value)]).isShowable
        }
        let free = PromptDetails.maxBytes - 5
        #expect(one(String(repeating: "x", count: free)))
        #expect(!one(String(repeating: "x", count: free + 1)))
        #expect(!one(String(repeating: "é", count: free / 2 + 1)), "the limit is in bytes")
        #expect(!one(" \n") && !one("x", name: "") && !one("x", tool: "") && !one("x", tool: "a\nb"))
        #expect(!one("x", name: String(repeating: "n", count: 65)))
        let field = PromptField(name: "a", value: "b")
        #expect(!PromptDetails(tool: "E", eventSeq: 1, fields: []).isShowable)
        #expect(!PromptDetails(tool: "E", eventSeq: 1, fields: Array(repeating: field, count: 33)).isShowable)
    }

    @Test func rowsKeepEveryCharacterAndNumberTheRealLines() {
        let long = String(repeating: "x", count: 950)
        let value = "one\n\n\t two \n" + long + "\n"
        let rows = PromptRow.rows(value)
        #expect(rows.map(\.line) == [1, 2, 3, 4, nil, nil, 5])
        let joined = rows.enumerated().map { ($1.line == nil || $0 == 0 ? "" : "\n") + $1.text }.joined()
        #expect(Array(joined.utf8) == Array(value.utf8))
        #expect(PromptRow.rows("") == [PromptRow(line: 1, text: "")])
    }

    @Test func printedDetailsShowNoValue() {
        let secret = edit("secret")
        #expect(!"\(secret)".contains("secret") && !String(reflecting: secret.fields).contains("secret"))
    }

    @Test func anAllowNeedsASignatureOverTheShownText() throws {
        let shown = edit()
        let hash = Base64URL.encode(PermissionDetailsMessage.hash(shown))
        let target = notice(prompt())
        #expect(try HostClient.allowRequest(target, shown: shown, approval: PromptApproval(auth: "sig", details: hash))
            == .allow(notice: "n1", eventSeq: 42, auth: "sig", details: hash))
        let other = Base64URL.encode(PermissionDetailsMessage.hash(edit("other")))
        #expect(throws: RelayEngineError.self) {
            try HostClient.allowRequest(target, shown: shown, approval: PromptApproval(auth: "sig", details: other))
        }
    }

    @Test func aLostOfferIsStillTheSamePrompt() {
        #expect(prompt().isSame(as: prompt(details: false)))
        #expect(!prompt().isSame(as: prompt(seq: 43)))
        #expect(!prompt().isSame(as: prompt(truncated: false)))
        #expect(!prompt().isSame(as: nil))
    }

    @Test func theDetailsErrorHasPlainWords() {
        let text = "The full request changed or is not available now. Nothing was sent."
        #expect(PermissionOutcome.from(error: RPCError.refused("details")) == .failed(text))
        #expect(PermissionOutcome.from(error: RPCError.refusedMessage(code: "stale", message: "m")) == .closed)
    }
}

@MainActor
struct PermissionReviewTests {
    /// A review whose text is on the screen.
    private func shown() async -> PermissionReview {
        let review = PermissionReview()
        review.offer(true)
        _ = await review.load(eventSeq: 42) { edit() }
        return review
    }

    @Test func anOlderComputerKeepsTheSummaryRule() async {
        let review = PermissionReview()
        review.offer(false)
        #expect(review.canAllow(prompt(truncated: false, details: false)))
        #expect(!review.canAllow(prompt(truncated: true, details: false)))
        #expect(!review.canAllow(nil))
        var asked = false
        _ = await review.load(eventSeq: 42) { asked = true; return edit() }
        #expect(!asked && review.details == nil, "no request without an offer")
    }

    @Test func allowNeedsTheTextAndItsEnd() async {
        let review = PermissionReview()
        review.offer(true)
        #expect(!review.canAllow(prompt(truncated: false)), "an offered text is read first")
        let closed = await review.load(eventSeq: 42) {
            #expect(review.phase == .loading && !review.canAllow(prompt()))
            return edit()
        }
        #expect(!closed && review.details == edit() && !review.canAllow(prompt()))
        review.endShown(review.generation - 1)
        #expect(!review.canAllow(prompt()), "the end of an older text does not count")
        review.endShown(review.generation)
        #expect(review.canAllow(prompt()))
        #expect(!review.canAllow(prompt(seq: 43)))
    }

    @Test func clearRemovesTheTextAndASecondLoadStartsAgain() async {
        let review = await shown()
        review.endShown(review.generation)
        review.clear()
        #expect(review.details == nil && !review.reachedEnd && !review.canAllow(prompt()))
        #expect(review.phase == .waiting)
        _ = await review.load(eventSeq: 42) { edit() }
        #expect(review.phase == .shown && !review.canAllow(prompt()), "read again to the end")
        review.offer(false)
        #expect(review.details == nil && review.phase == .summary)
    }

    @Test func anAnswerAfterClearIsDropped() async {
        let review = PermissionReview()
        review.offer(true)
        _ = await review.load(eventSeq: 42) {
            review.clear()
            return edit()
        }
        #expect(review.details == nil && review.phase == .waiting)
    }

    @Test func aRefusedAnswerClearsTheText() async {
        let review = await shown()
        review.endShown(review.generation)
        #expect(!review.failed(RPCError.refused("details")))
        #expect(review.details == nil && !review.canAllow(prompt(truncated: false)))
        #expect(review.phase == .blocked(RemoteErrorText.text("details")))
        review.retry()
        #expect(review.phase == .waiting)

        let stale = await shown()
        #expect(stale.failed(RPCError.refused("stale")), "the request is closed")
        #expect(stale.details == nil && !stale.canAllow(prompt(truncated: false)))
    }

    @Test func loadErrorsNeverTurnAllowOn() async {
        func load(_ error: Error) async -> (PermissionReview, Bool) {
            let review = PermissionReview()
            review.offer(true)
            let closed = await review.load(eventSeq: 42) { throw error }
            return (review, closed)
        }
        for code in ["details", "limit", "auth"] {
            let (review, closed) = await load(RPCError.refused(code))
            #expect(!closed && review.phase == .blocked(RemoteErrorText.text(code)))
            #expect(!review.canAllow(prompt(truncated: false)))
        }
        #expect(await load(RPCError.refused("stale")).1)
        let (dropped, _) = await load(RPCError.closed)
        #expect(dropped.phase == .waiting, "the next connection loads it")
        // The session's own daemon is older: the summary rule.
        let (older, _) = await load(RPCError.refused("unsupported"))
        #expect(older.phase == .summary && older.canAllow(prompt(truncated: false)) && !older.canAllow(prompt()))
        older.offer(true)
        #expect(older.phase == .summary, "not asked again")
    }

    @Test func aWrongEventOrHiddenTextIsRefused() async {
        let review = PermissionReview()
        review.offer(true)
        #expect(await review.load(eventSeq: 42) { edit(seq: 43) })
        #expect(review.details == nil)
        let hidden = PermissionReview()
        hidden.offer(true)
        #expect(await hidden.load(eventSeq: 42) { edit("a\u{202e}b") } == false)
        #expect(hidden.details == nil && hidden.phase == .blocked(RemoteErrorText.text("details")))
    }

    @Test func onlyErrorsAboutTheRequestClearTheText() {
        for code in ["details", "stale", "not_found", "unsupported"] {
            #expect(RPCError.refused(code).endsReview)
        }
        #expect(RPCError.closed.endsReview && RPCError.timeout.endsReview)
        #expect(!RPCError.refused("limit").endsReview && !RPCError.refused("auth").endsReview)
    }
}
