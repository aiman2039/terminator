import Foundation
import Testing
@testable import TerminatorRemote

struct ReviewDecodingTests {
    private func message(_ json: String) throws -> IncomingMessage {
        try IncomingMessage.decode(Data(json.utf8))
    }

    @Test func decodesSummaryWithChipsCountsAndBase() throws {
        let json = #"{"id":1,"ok":true,"review":{"kind":"summary","summary":{"project":"p1","name":"app","remote":false,"branch":"feature","head":"abcdef12","base":"12345678","unstaged":2,"staged":1,"branch_changes":3,"chips":[{"kind":"pr","number":7,"title":"Add review","url":"https://github.com/acme/app/pull/7","state":"OPEN"},{"kind":"issue","number":12,"title":"issue 12","url":"https://github.com/acme/app/issues/12"}]}}}"#
        let reply = try message(json)
        guard case let .summary(summary) = try #require(reply.review) else {
            Issue.record("not a summary")
            return
        }
        #expect(summary.branch == "feature")
        #expect(summary.unstaged == 2 && summary.staged == 1 && summary.branchChanges == 3)
        #expect(summary.chips.count == 2)
        #expect(summary.chips.first?.kind == "pr" && summary.chips.first?.number == 7)
    }

    @Test func decodesChangesDiffTreeSearchPreviewHistoryBlameCommit() throws {
        let changes = try message(#"{"id":2,"ok":true,"review":{"kind":"changes","scope":"staged","changes":[{"path":"a.rs","status":"M ","added":2,"deleted":1}],"truncated":false}}"#)
        #expect(changes.review == .changes(scope: .staged, changes: [ReviewChange(path: "a.rs", status: "M ", added: 2, deleted: 1)], truncated: false))
        let truncatedChanges = try message(#"{"id":2,"ok":true,"review":{"kind":"changes","scope":"branch","changes":[],"truncated":true}}"#)
        #expect(truncatedChanges.review == .changes(scope: .branch, changes: [], truncated: true))

        let diff = try message(#"{"id":3,"ok":true,"review":{"kind":"diff","path":"a.rs","scope":"unstaged","unified":"@@ -1 +1 @@\n-old\n+new","added":1,"deleted":1}}"#)
        guard case let .diff(parsedDiff) = try #require(diff.review) else {
            Issue.record("not diff")
            return
        }
        #expect(parsedDiff.path == "a.rs" && parsedDiff.added == 1 && parsedDiff.deleted == 1 && !parsedDiff.truncated)

        let tree = try message(#"{"id":4,"ok":true,"review":{"kind":"tree","path":"src","entries":[{"name":"a.rs","path":"src/a.rs","directory":false,"bytes":12}],"truncated":false}}"#)
        guard case let .tree(path, entries, _) = try #require(tree.review) else {
            Issue.record("not tree")
            return
        }
        #expect(path == "src" && entries.first?.path == "src/a.rs" && entries.first?.bytes == 12)

        let search = try message(#"{"id":5,"ok":true,"review":{"kind":"search","query":"lib","paths":["src/lib.rs"],"truncated":false}}"#)
        guard case let .search(result) = try #require(search.review) else {
            Issue.record("not search")
            return
        }
        #expect(result.paths == ["src/lib.rs"])

        let preview = try message(#"{"id":6,"ok":true,"review":{"kind":"preview","preview":{"path":"a.rs","text":"hello","binary":false,"truncated":true,"bytes":99}}}"#)
        guard case let .preview(parsedPreview) = try #require(preview.review) else {
            Issue.record("not preview")
            return
        }
        #expect(parsedPreview.text == "hello" && parsedPreview.truncated && parsedPreview.bytes == 99)

        let image = try message(#"{"id":7,"ok":true,"review":{"kind":"preview","preview":{"path":"a.png","text":"","binary":true,"truncated":false,"bytes":4,"base64":"AQID","media_type":"image/png"}}}"#)
        guard case let .preview(imagePreview) = try #require(image.review) else {
            Issue.record("not preview")
            return
        }
        #expect(imagePreview.base64 == "AQID" && imagePreview.mediaType == "image/png")

        let history = try message(#"{"id":8,"ok":true,"review":{"kind":"history","path":"a.rs","commits":[{"hash":"abcdef0123456789","short":"abcdef0","author":"A","date":"2026-01-02","subject":"Change"}],"truncated":false}}"#)
        guard case let .history(_, commits, _) = try #require(history.review) else {
            Issue.record("not history")
            return
        }
        #expect(commits.first?.subject == "Change")
        let truncatedHistory = try message(#"{"id":8,"ok":true,"review":{"kind":"history","path":"a.rs","commits":[],"truncated":true}}"#)
        #expect(truncatedHistory.review == .history(path: "a.rs", commits: [], truncated: true))

        let blame = try message(#"{"id":9,"ok":true,"review":{"kind":"blame","path":"a.rs","lines":[{"line":1,"hash":"0000000000000000000000000000000000000000","short":"Working tree","author":"","date":"","summary":"","text":"new","uncommitted":true}],"truncated":false}}"#)
        guard case let .blame(_, lines, _) = try #require(blame.review) else {
            Issue.record("not blame")
            return
        }
        #expect(lines.first?.uncommitted == true && lines.first?.text == "new")

        let commit = try message(#"{"id":10,"ok":true,"review":{"kind":"commit","commit":{"hash":"abcdef0123456789","short":"abcdef0","author":"A","email":"a@b","date":"2026-01-02","subject":"Change","message":"Change (#12)","files":[{"path":"a.rs","status":"M"}],"unified":"+new","truncated":false,"chips":[]}}}"#)
        guard case let .commit(detail) = try #require(commit.review) else {
            Issue.record("not commit")
            return
        }
        #expect(detail.subject == "Change" && detail.files.first?.path == "a.rs")
    }

    @Test func decodesErrorsMessagesAndNoticeProjectId() throws {
        let failed = try message(#"{"id":1,"ok":false,"error":"failed","message":"This project is not a Git repository."}"#)
        #expect(failed.ok == false && failed.error == "failed" && failed.message == "This project is not a Git repository.")
        let notice = try message(#"{"op":"notices","items":[{"id":"n1","agent":"claude","project":"app","project_id":"p1","state":"waiting_input"}]}"#)
        #expect(notice.items?.first?.projectId == "p1")
        let old = try message(#"{"op":"notices","items":[{"id":"n1","state":"waiting_input"}]}"#)
        #expect(old.items?.first?.projectId == nil)
    }

    @Test func reviewRequestsUseTheAllowlistedShapes() throws {
        let cases: [(AppRequest, String)] = [
            (.reviewSummary(project: "p1"), "review_summary"),
            (.reviewChanges(project: "p1", scope: .staged), "review_changes"),
            (.reviewDiff(project: "p1", path: "a.rs", scope: .unstaged), "review_diff"),
            (.reviewTree(project: "p1", path: ""), "review_tree"),
            (.reviewSearch(project: "p1", query: "lib"), "review_search"),
            (.reviewPreview(project: "p1", path: "a.rs"), "review_preview"),
            (.reviewHistory(project: "p1", path: "a.rs"), "review_history"),
            (.reviewBlame(project: "p1", path: "a.rs"), "review_blame"),
            (.reviewCommit(project: "p1", hash: "abcdef0"), "review_commit"),
        ]
        for (request, op) in cases {
            let data = try request.json(id: 5)
            let object = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
            #expect(object["id"] as? Int == 5)
            #expect(object["op"] as? String == op)
            #expect(object["project"] as? String == "p1")
        }
        let diff = try #require(try JSONSerialization.jsonObject(with: try AppRequest.reviewDiff(project: "p", path: "a", scope: .branch).json(id: 1)) as? [String: Any])
        #expect(diff["scope"] as? String == "branch")
        #expect(diff["path"] as? String == "a")
        let signed = try #require(try JSONSerialization.jsonObject(with: try AppRequest.reviewPreview(
            project: "p", path: "a", auth: "sig", openCtr: 7
        ).json(id: 2)) as? [String: Any])
        #expect(signed["auth"] as? String == "sig")
        #expect(signed["open_ctr"] as? Int == 7)
        #expect(signed["op"] as? String == "review_preview")
        #expect(AppRequest.reviewSearch(project: "p", query: "q").isReview)
        #expect(!AppRequest.list.isReview)
        #expect(!AppRequest.reviewCancel(request: 3).isReview)
        let cancel = try #require(try JSONSerialization.jsonObject(with: try AppRequest.reviewCancel(request: 9).json(id: 2)) as? [String: Any])
        #expect(cancel["op"] as? String == "review_cancel")
        #expect(cancel["request"] as? Int == 9)
    }
}

struct ReviewRevTests {
    private let full = String(repeating: "a", count: 40)

    @Test func acceptsOnlyFullLowercaseHashes() {
        #expect(ReviewRev.isFullHash(full))
        #expect(ReviewRev.isFullHash(String(repeating: "0123456789abcdef", count: 4)))
        for bad in ["", "abcdef0", "HEAD", String(repeating: "A", count: 40),
                    String(repeating: "a", count: 41), "--" + String(repeating: "a", count: 38),
                    String(repeating: "g", count: 40)] {
            #expect(!ReviewRev.isFullHash(bad), "\(bad)")
        }
        #expect(ReviewRev.short(full, known: "aaaaaaa") == "aaaaaaa")
        #expect(ReviewRev.short(full, known: nil) == "aaaaaaaa")
    }

    @Test func previewRequestCarriesRevOnlyWhenSet() throws {
        let at = try #require(try JSONSerialization.jsonObject(with: try AppRequest.reviewPreview(
            project: "p", path: "a.rs", rev: full, auth: "sig", openCtr: 3
        ).json(id: 1)) as? [String: Any])
        #expect(at["rev"] as? String == full)
        #expect(at["auth"] as? String == "sig")
        let current = try #require(try JSONSerialization.jsonObject(with: try AppRequest.reviewPreview(
            project: "p", path: "a.rs"
        ).json(id: 2)) as? [String: Any])
        #expect(current["rev"] == nil)
    }

    @Test func detectsOlderComputersThatIgnoreOrRefuseRev() throws {
        let json = #"{"id":6,"ok":true,"review":{"kind":"preview","preview":{"path":"a.rs","text":"x","binary":false,"truncated":false,"bytes":1,"rev":"\#(full)"}}}"#
        let at = try IncomingMessage.decode(Data(json.utf8))
        guard case let .preview(preview) = try #require(at.review) else {
            Issue.record("not preview")
            return
        }
        #expect(preview.rev == full)
        #expect(ReviewRev.isAtCommit(preview, rev: full))
        // An older daemon ignores `rev` and sends the current file without it.
        let old = ReviewPreview(path: "a.rs", text: "x", binary: false, truncated: false, bytes: 1)
        #expect(!ReviewRev.isAtCommit(old, rev: full))
        #expect(ReviewRev.shouldFallBack(RPCError.refused("invalid")))
        #expect(ReviewRev.shouldFallBack(RPCError.refusedMessage(code: "unsupported", message: "no")))
        #expect(!ReviewRev.shouldFallBack(RPCError.refusedMessage(code: "failed", message: "File not found at that commit")))
        #expect(!ReviewRev.shouldFallBack(RPCError.refused("auth")))
        #expect(!ReviewRev.shouldFallBack(RPCError.timeout))
    }
}

struct ReviewDiffParserTests {
    @Test func colorsLinesAndNumbersThem() {
        let rows = ReviewDiffParser.parse("@@ -1,2 +1,2 @@\n keep\n-old\n+new\n")
        #expect(rows.contains(.context(run: -1, index: 0, total: 0, old: 1, new: 1, text: "keep")))
        #expect(rows.contains(.remove(old: 2, new: nil, text: "old")))
        #expect(rows.contains(.add(old: nil, new: 2, text: "new")))
        #expect(rows[1].displayLine == 1)
        #expect(rows[2].displayLine == 2)
        #expect(rows[3].displayLine == 2)
    }


    @Test func linesStartingWithPlusPlusOrMinusMinusAreContentInsideAHunk() {
        let rows = ReviewDiffParser.parse("@@ -1,2 +1,2 @@\n---old\n+++new\n keep\n")
        #expect(rows.contains(.remove(old: 1, new: nil, text: "--old")))
        #expect(rows.contains(.add(old: nil, new: 1, text: "++new")))
        #expect(!rows.contains { row in
            if case let .meta(text) = row { return text == "---old" || text == "+++new" }
            return false
        })
    }

    @Test func secondFileHeaderAfterTheHunkIsMetaAgain() {
        let text = """
        --- a/one
        +++ b/one
        @@ -1 +1 @@
        -a
        +b
        --- a/two
        +++ b/two
        @@ -1 +1 @@
        -c
        +d
        """
        let rows = ReviewDiffParser.parse(text)
        #expect(rows.contains(.meta("--- a/two")))
        #expect(rows.contains(.meta("+++ b/two")))
        #expect(rows.contains(.remove(old: 1, new: nil, text: "c")))
        #expect(rows.contains(.add(old: nil, new: 1, text: "d")))
    }

    @Test func longContextRunFoldsAndExpands() {
        let context = (0..<10).map { " line\($0)" }.joined(separator: "\n")
        let rows = ReviewDiffParser.parse("@@ -1,10 +1,11 @@\n\(context)\n+added\n")
        let folded = ReviewDiffParser.visible(rows, expanded: [])
        #expect(folded.contains { $0.expandInfo?.count == 4 })
        #expect(!folded.contains { $0.text == "line4" })
        #expect(folded.contains { $0.text == "line0" })
        #expect(folded.contains { $0.text == "line9" })
        let expanded = ReviewDiffParser.visible(rows, expanded: [0])
        #expect(!expanded.contains { $0.expandInfo != nil })
        #expect(expanded.contains { $0.text == "line4" })
    }
}
