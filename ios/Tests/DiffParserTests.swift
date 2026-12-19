import Foundation
import Testing
@testable import TerminatorRemote

struct DiffParserTests {
    private let multiFile = """
    diff --git a/src/a.swift b/src/a.swift
    index 1111111..2222222 100644
    --- a/src/a.swift
    +++ b/src/a.swift
    @@ -1,3 +1,3 @@
     let a = 1
    -let b = 2
    +let b = 3
     let c = 3
    diff --git a/README.md b/README.md
    new file mode 100644
    --- /dev/null
    +++ b/README.md
    @@ -0,0 +1,2 @@
    +hello
    +world
    """

    @Test func parsesFilesLineNumbersAndCounts() {
        let files = DiffParser.parse(multiFile)
        #expect(files.count == 2)
        let first = files[0]
        #expect(first.path == "src/a.swift")
        #expect(first.added == 1)
        #expect(first.removed == 1)
        let lines = first.lines.filter { $0.kind == .add || $0.kind == .remove || $0.kind == .context }
        #expect(lines.map(\.kind) == [.context, .remove, .add, .context])
        #expect(lines.map(\.oldLine) == [1, 2, nil, 3])
        #expect(lines.map(\.newLine) == [1, nil, 2, 3])
        #expect(lines[1].text == "let b = 2")
        #expect(first.lines.contains { $0.kind == .hunk && $0.text.hasPrefix("@@ -1,3 +1,3 @@") })
        #expect(first.lines.contains { $0.kind == .meta && $0.text.hasPrefix("index ") })

        let second = files[1]
        #expect(second.path == "README.md")
        #expect(second.added == 2)
        #expect(second.removed == 0)
        #expect(second.lines.filter { $0.kind == .add }.map(\.text) == ["hello", "world"])
    }

    @Test func plainUnifiedTextUsesTheFallbackPath() {
        let files = DiffParser.parse("@@ -1 +1 @@\n-old\n+new\n", fallbackPath: "notes.txt")
        #expect(files.count == 1)
        #expect(files[0].path == "notes.txt")
        #expect(files[0].added == 1)
        #expect(files[0].removed == 1)
        #expect(files[0].lines.first?.kind == .hunk)
        #expect(files[0].lines.last?.kind == .add)
    }

    @Test func emptyDiffIsOneEmptyFile() {
        let files = DiffParser.parse("", fallbackPath: "File.swift")
        #expect(files == [DiffFile(path: "File.swift", lines: [])])
        #expect(files[0].added == 0 && files[0].removed == 0)
    }

    @Test func deletionKeepsTheOldPath() {
        let files = DiffParser.parse("""
        diff --git a/old.txt b/old.txt
        deleted file mode 100644
        --- a/old.txt
        +++ /dev/null
        @@ -1 +0,0 @@
        -bye
        """)
        #expect(files[0].path == "old.txt")
        #expect(files[0].removed == 1)
        #expect(files[0].added == 0)
    }

    @Test func removedAndAddedLinesThatLookLikeHeadersStayContent() {
        let files = DiffParser.parse("""
        diff --git a/x.txt b/x.txt
        --- a/x.txt
        +++ b/x.txt
        @@ -1,3 +1,3 @@
         keep
        --- old
        +++ new
         tail
        """)
        #expect(files.count == 1)
        #expect(files[0].path == "x.txt")
        let content = files[0].lines.filter {
            $0.kind == .remove || $0.kind == .add || $0.kind == .context
        }
        #expect(content.map(\.kind) == [.context, .remove, .add, .context])
        #expect(content.map(\.text) == ["keep", "-- old", "++ new", "tail"])
        #expect(content.map(\.oldLine) == [1, 2, nil, 3])
        #expect(content.map(\.newLine) == [1, nil, 2, 3])
        #expect(files[0].added == 1)
        #expect(files[0].removed == 1)
    }

    @Test func hunkCountsDecideWhenHeaderLookingLinesAreContent() {
        let files = DiffParser.parse("""
        @@ -1,2 +1,2 @@
        --- removed
        +++ added
        """, fallbackPath: "notes.txt")
        #expect(files.count == 1)
        #expect(files[0].path == "notes.txt")
        let content = files[0].lines.filter { $0.kind == .add || $0.kind == .remove }
        #expect(content.map(\.kind) == [.remove, .add])
        #expect(content.map(\.text) == ["-- removed", "++ added"])
    }

    @Test func plainMultiFileUnifiedDiffSplitsFiles() {
        let files = DiffParser.parse("""
        --- a/one.txt
        +++ b/one.txt
        @@ -1 +1 @@
        -old one
        +new one
        --- a/two.txt
        +++ b/two.txt
        @@ -1,2 +1,2 @@
         keep
        -old two
        +new two
        """)
        #expect(files.map(\.path) == ["one.txt", "two.txt"])
        #expect(files[0].added == 1)
        #expect(files[0].removed == 1)
        #expect(files[0].lines.filter { $0.kind == .remove || $0.kind == .add }.map(\.text) == ["old one", "new one"])
        #expect(files[1].added == 1)
        #expect(files[1].removed == 1)
        #expect(files[1].lines.filter { $0.kind == .context }.map(\.text) == ["keep"])
        #expect(files[1].lines.filter { $0.kind == .remove || $0.kind == .add }.map(\.text) == ["old two", "new two"])
    }
}
