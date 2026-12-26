import Foundation
import Testing
@testable import TerminatorRemote

private let darkText = RGB(0.86, 0.91, 0.96)
private let darkBackground = RGB(0.04, 0.06, 0.09)
private let lightText = RGB(0.11, 0.11, 0.12)
private let lightBackground = RGB.white

struct TerminalColorMapTests {
    @Test func ansi16FollowsThePaletteBrightness() {
        let darkGreen = TerminalColorMap.rgb(.index(2), dark: true, text: darkText, background: darkBackground)
        let lightGreen = TerminalColorMap.rgb(.index(2), dark: false, text: lightText, background: lightBackground)
        #expect(darkGreen != lightGreen)
        #expect(darkGreen.contrast(with: darkBackground) >= 3)
        #expect(lightGreen.contrast(with: lightBackground) >= 3)
    }

    @Test func cubeAndGrayRampMatchXterm() {
        #expect(TerminalColorMap.rgb(.index(16), dark: true, text: darkText, background: darkBackground) == .black)
        #expect(TerminalColorMap.rgb(.index(231), dark: true, text: darkText, background: darkBackground) == .white)
        #expect(TerminalColorMap.rgb(.index(196), dark: true, text: darkText, background: darkBackground)
            == RGB(bytes: 255, 0, 0))
        #expect(TerminalColorMap.rgb(.index(232), dark: true, text: darkText, background: darkBackground)
            == RGB(bytes: 8, 8, 8))
        #expect(TerminalColorMap.rgb(.index(255), dark: true, text: darkText, background: darkBackground)
            == RGB(bytes: 238, 238, 238))
        #expect(TerminalColorMap.rgb(.rgb(1, 2, 3), dark: true, text: darkText, background: darkBackground)
            == RGB(bytes: 1, 2, 3))
    }

    @Test func defaultsUseThePalette() {
        let plain = TerminalColorMap.resolve(
            fg: nil, bg: nil, inverse: false, dark: true, text: darkText, background: darkBackground
        )
        #expect(plain.fg == nil && plain.bg == nil)
        let inverse = TerminalColorMap.resolve(
            fg: nil, bg: nil, inverse: true, dark: true, text: darkText, background: darkBackground
        )
        #expect(inverse.fg == darkBackground)
        #expect(inverse.bg == darkText)
    }

    @Test func unreadableForegroundFallsBack() {
        // Near-white text on a light Reader: back to the palette text.
        let onPalette = TerminalColorMap.resolve(
            fg: .rgb(250, 250, 250), bg: nil, inverse: false, dark: false, text: lightText, background: lightBackground
        )
        #expect(onPalette.fg == nil)
        // Black on black cell background: white.
        let onCell = TerminalColorMap.resolve(
            fg: .rgb(0, 0, 0), bg: .rgb(10, 10, 10), inverse: false, dark: true,
            text: darkText, background: darkBackground
        )
        #expect(onCell.fg == .white)
        // Default text on a light cell background on a dark Reader: black.
        let lightCell = TerminalColorMap.resolve(
            fg: nil, bg: .rgb(250, 250, 250), inverse: false, dark: true,
            text: darkText, background: darkBackground
        )
        #expect(lightCell.fg == .black)
        // Readable colors stay.
        let red = TerminalColorMap.resolve(
            fg: .index(1), bg: nil, inverse: false, dark: true, text: darkText, background: darkBackground
        )
        #expect(red.fg == TerminalColorMap.rgb(.index(1), dark: true, text: darkText, background: darkBackground))
    }
}

struct TerminalReaderContentTests {
    private let red = ReaderCellStyle(fg: .index(1))

    @Test func cleanKeepsRunsOnJoinedAndTrimmedLines() {
        let rows = [
            TerminalReaderLine("ab", runs: [ReaderRun(location: 0, length: 2, style: red)]),
            TerminalReaderLine("cd   ", wrapped: true, runs: [ReaderRun(location: 1, length: 4, style: red)]),
            TerminalReaderLine("   "),
            TerminalReaderLine("   "),
            TerminalReaderLine("ef", runs: [ReaderRun(location: 1, length: 1, style: red)]),
        ]
        let content = TerminalReaderText.build(rows)
        #expect(content.text == "abcd\n\nef")
        #expect(content.runs == [
            ReaderRun(location: 0, length: 2, style: red),
            ReaderRun(location: 3, length: 1, style: red),
            ReaderRun(location: 7, length: 1, style: red),
        ])
        #expect(TerminalReaderText.clean(rows) == content.text)
    }

    @Test func sliceClipsAndShifts() {
        let runs = [
            ReaderRun(location: 0, length: 4, style: red),
            ReaderRun(location: 6, length: 4, style: red),
            ReaderRun(location: 12, length: 2, style: red),
        ]
        #expect(ReaderRuns.slice(runs, from: 2, to: 8) == [
            ReaderRun(location: 0, length: 2, style: red),
            ReaderRun(location: 4, length: 2, style: red),
        ])
        #expect(ReaderRuns.slice(runs, from: 10, to: 12).isEmpty)
    }

    @Test func firstChangeFindsRestyledText() {
        let old = [ReaderRun(location: 0, length: 2, style: red), ReaderRun(location: 5, length: 2, style: red)]
        #expect(ReaderRuns.firstChange(old: old, removedHead: 0, new: old) == nil)
        var moved = old
        moved[1].location = 8
        #expect(ReaderRuns.firstChange(old: old, removedHead: 0, new: moved) == 5)
        #expect(ReaderRuns.firstChange(old: old, removedHead: 0, new: [old[0]]) == 5)
        let trimmed = [ReaderRun(location: 1, length: 2, style: red)]
        #expect(ReaderRuns.firstChange(old: old, removedHead: 4, new: trimmed) == nil)
    }

    @Test func blankCellsJoinARunWhenTheyLookTheSame() {
        let colored = ReaderCellStyle(fg: .index(1))
        #expect(ReaderCellStyle.plain.blankLooksLike(colored))
        let background = ReaderCellStyle(bg: .index(4))
        #expect(!ReaderCellStyle.plain.blankLooksLike(background))
        let underlined = ReaderCellStyle(flags: .underline)
        #expect(!ReaderCellStyle.plain.blankLooksLike(underlined))
    }
}

struct MarkdownBlocksTests {
    @Test func parsesHeadingsListsQuotesRulesAndParagraphs() {
        let text = """
        # Title
        Some **bold** text
        continues here.

        - one
          - nested
        * [x] done
        2. second

        > quoted
        > more
        ---
        #hashtag stays
        """
        #expect(MarkdownBlocks.parse(text) == [
            .heading(level: 1, text: "Title"),
            .paragraph("Some **bold** text\ncontinues here."),
            .listItem(marker: "•", depth: 0, text: "one"),
            .listItem(marker: "•", depth: 1, text: "nested"),
            .listItem(marker: "•", depth: 0, text: "☑ done"),
            .listItem(marker: "2.", depth: 0, text: "second"),
            .quote("quoted\nmore"),
            .rule,
            .paragraph("#hashtag stays"),
        ])
    }

    @Test func fencedCodeKeepsItsLinesAndLanguage() {
        let text = "Before\n```swift\nlet a = 1\n\n  # not a heading\n```\nAfter\n~~~\nraw\n"
        #expect(MarkdownBlocks.parse(text) == [
            .paragraph("Before"),
            .code(language: "swift", lines: ["let a = 1", "", "  # not a heading"]),
            .paragraph("After"),
            .code(language: "", lines: ["raw", ""]),
        ])
    }

    @Test func diffBlocksAreDetected() {
        #expect(MarkdownBlocks.isDiff(language: "diff", lines: []))
        #expect(MarkdownBlocks.isDiff(language: "", lines: ["@@ -1 +1 @@", "-a", "+b"]))
        #expect(MarkdownBlocks.isDiff(language: "", lines: [" ctx", "-a", "+b"]))
        #expect(!MarkdownBlocks.isDiff(language: "", lines: ["- item", "- item"]))
        #expect(!MarkdownBlocks.isDiff(language: "swift", lines: ["-a", "+b"]))
        #expect(!MarkdownBlocks.isDiff(language: "", lines: ["x = 1", "-a", "+b"]))
        #expect(MarkdownBlocks.diffKind("+++ b/file") == .header)
        #expect(MarkdownBlocks.diffKind("@@ -1 +1 @@") == .hunk)
        #expect(MarkdownBlocks.diffKind("+x") == .added)
        #expect(MarkdownBlocks.diffKind("-x") == .removed)
        #expect(MarkdownBlocks.diffKind(" x") == nil)
    }

    @Test func chatTranscriptTextIsMarkdown() {
        let turns = [
            ChatTurn(index: 1, role: "user", text: "hi", tool: nil, path: nil, unified: nil),
            ChatTurn(index: 2, role: "assistant", text: "## Done", tool: nil, path: nil, unified: nil),
        ]
        let text = ChatTranscriptText.text(turns)
        #expect(text == "**You**\nhi\n\n## Done")
        #expect(MarkdownBlocks.parse(text) == [.paragraph("**You**\nhi"), .heading(level: 2, text: "Done")])
    }
}

struct MarkdownTableTests {
    private func table(_ text: String) -> MarkdownTable? {
        guard case let .table(table)? = MarkdownBlocks.parse(text).first else { return nil }
        return table
    }

    @Test func parsesATableBetweenParagraphs() throws {
        let blocks = MarkdownBlocks.parse("Intro\n| A | B | C |\n|---|:-:|--:|\n| 1 | **2** | 3 |\nAfter")
        #expect(blocks.count == 3)
        #expect(blocks.first == .paragraph("Intro"))
        #expect(blocks.last == .paragraph("After"))
        guard case let .table(table) = blocks[1] else {
            Issue.record("expected a table")
            return
        }
        #expect(table.header == ["A", "B", "C"])
        #expect(table.alignments == [.leading, .center, .trailing])
        #expect(table.rows == [["1", "**2**", "3"]])
    }

    @Test func rowsMatchTheHeaderWidth() {
        let found = table("a | b\n--- | ---\nx\\|y |\n1 | 2 | 3\n| | z |\nl1<br>l2 | m")
        #expect(found?.rows == [["x|y", ""], ["1", "2"], ["", "z"], ["l1\nl2", "m"]])
    }

    @Test func breaksInCodeSpansStayText() {
        let found = table("a | b\n--- | ---\n`<br>` | x<br>`` ` <BR/> `` <br/> y\n\\`p<br>q\\` | `open<br>z")
        #expect(found?.rows == [["`<br>`", "x\n`` ` <BR/> ``\ny"], ["\\`p\nq\\`", "`open\nz"]])
    }

    @Test func aPipeInACodeSpanStaysInItsCell() {
        let found = table("| `a|b` | Does |\n|---|---|\n| `x || y` | `p \\| q` |\n| 1 | 2 | 3 |\n| `open | z |")
        #expect(found?.header == ["`a|b`", "Does"])
        #expect(found?.rows == [["`x || y`", "`p | q`"], ["1", "2"], ["`open", "z"]])
    }

    @Test func findsATableAlsoInAQuote() {
        #expect(MarkdownBlocks.hasTable("Report:\n| a |\n|---|\n| 1 |"))
        #expect(MarkdownBlocks.hasTable("> | a | b |\n> |---|---|\n> | 1 | 2 |"))
        #expect(!MarkdownBlocks.hasTable("a | b - c"))
        #expect(!MarkdownBlocks.hasTable("```\n| a |\n|---|\n```"))
        #expect(!MarkdownBlocks.hasTable(String(repeating: "> ", count: 5000) + "| a - b"))
    }

    @Test func pipesWithoutADelimiterRowStayText() {
        #expect(MarkdownBlocks.parse("a | b\nc | d") == [.paragraph("a | b\nc | d")])
        #expect(MarkdownBlocks.parse("a | b\n|---|") == [.paragraph("a | b\n|---|")])
        #expect(MarkdownBlocks.parse("```\n| a |\n|---|\n```") == [.code(language: "", lines: ["| a |", "|---|"])])
    }

    @Test func anotherBlockEndsTheTable() {
        let blocks = MarkdownBlocks.parse("| a |\n|---|\n| 1 |\n- item | x\n# Head")
        #expect(blocks.count == 3)
        #expect(blocks.dropFirst().first == .listItem(marker: "•", depth: 0, text: "item | x"))
    }
}

struct TableColumnsTests {
    @Test func columnsThatFitKeepTheirWidth() {
        #expect(TableColumns.widths(natural: [50, 100], minimum: 84, available: 300) == [50, 100])
    }

    @Test func wideColumnsShareTheScreen() {
        let widths = TableColumns.widths(natural: [40, 120, 1500], minimum: 84, available: 309)
        #expect(abs(widths.reduce(0, +) - 309) < 1)
        #expect(widths[0] == 40)
        #expect(widths[1] >= 84 && widths[1] <= 120)
        #expect(widths[2] > widths[1])
    }

    @Test func tooManyColumnsKeepTheMinimum() {
        #expect(TableColumns.widths(natural: [500, 20, 500], minimum: 84, available: 0) == [84, 20, 84])
    }
}

struct ChatLinkMarkdownTests {
    private func render(_ text: String) -> AttributedString {
        LinkText.attributed(text, project: nil, room: nil)
    }

    private func links(_ text: AttributedString) -> [String] {
        text.runs.compactMap { $0.link?.absoluteString }
    }

    @Test func emphasisAroundALinkIsKept() {
        for mark in ["**", "_", "~~", "***"] {
            let out = render("\(mark)[Handy](https://handy.computer)\(mark), free")
            #expect(String(out.characters) == "Handy https://handy.computer , free", "\(mark)")
            #expect(links(out) == ["https://handy.computer"], "\(mark)")
        }
        let bold = render("**[Handy](https://handy.computer)**")
        #expect(bold.runs.allSatisfy { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true || bold[$0.range].characters.allSatisfy(\.isWhitespace) })
    }

    @Test func emphasisAfterALinkStillOpens() {
        let out = render("[a](https://a.example)**b** ([c](https://c.example))")
        #expect(String(out.characters) == "a https://a.example b (c https://c.example )")
        #expect(links(out) == ["https://a.example", "https://c.example"])
    }
}
