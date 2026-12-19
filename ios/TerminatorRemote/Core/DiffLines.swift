import Foundation

/// One line of a unified diff, with its old and new line numbers.
enum DiffLineKind: Equatable {
    case hunk
    case meta
    case add
    case remove
    case context
    case note
}

struct DiffLine: Equatable, Identifiable {
    let id: Int
    let kind: DiffLineKind
    let text: String
    let oldLine: Int?
    let newLine: Int?
}

/// One file inside a unified diff (a chat turn or a multi-file review).
struct DiffFile: Equatable {
    let path: String
    let lines: [DiffLine]

    var added: Int { lines.filter { $0.kind == .add }.count }
    var removed: Int { lines.filter { $0.kind == .remove }.count }
}

enum DiffParser {
    /// Parses standard `git diff` style unified text and plain multi-file
    /// unified text. Hunk line counts decide whether a line is content or a
    /// file header, so removed lines starting with `--` and added lines
    /// starting with `++` stay content lines. Plain text with no `diff --git`
    /// or `---` header becomes one file named `fallbackPath`.
    static func parse(_ unified: String, fallbackPath: String = "Diff") -> [DiffFile] {
        if unified.isEmpty { return [DiffFile(path: fallbackPath, lines: [])] }
        var files: [DiffFile] = []
        var currentPath = fallbackPath
        var currentLines: [DiffLine] = []
        var started = false
        var lineID = 0
        var oldLine: Int?
        var newLine: Int?
        var pendingOldPath: String?
        var gitHeaderPending = false
        var hunkOldRemaining = 0
        var hunkNewRemaining = 0
        var inHunk = false

        func resetFile() {
            currentPath = fallbackPath
            currentLines = []
            started = false
            lineID = 0
            oldLine = nil
            newLine = nil
            pendingOldPath = nil
            gitHeaderPending = false
            hunkOldRemaining = 0
            hunkNewRemaining = 0
            inHunk = false
        }

        func flush() {
            if started || !currentLines.isEmpty {
                let display = currentPath.trimmingCharacters(in: .whitespaces)
                files.append(DiffFile(path: display.isEmpty ? fallbackPath : display, lines: currentLines))
            }
            resetFile()
        }

        func append(_ kind: DiffLineKind, text: String, old: Int? = nil, new: Int? = nil) {
            currentLines.append(DiffLine(id: lineID, kind: kind, text: text, oldLine: old, newLine: new))
            lineID += 1
        }

        let rawLines = unified.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        for raw in rawLines {
            // "\ No newline at end of file" is a note, never a header or hunk line.
            if raw.hasPrefix("\\") {
                append(.note, text: raw)
                continue
            }

            // Inside a hunk, line counts decide what is content. A removed
            // line "-- text" is "--- text" here and an added line "++ text" is
            // "+++ text"; both are content, not file headers.
            if inHunk {
                var consumed = false
                if raw.hasPrefix("-"), hunkOldRemaining > 0 {
                    append(.remove, text: String(raw.dropFirst()), old: oldLine)
                    oldLine = oldLine.map { $0 + 1 }
                    hunkOldRemaining -= 1
                    consumed = true
                } else if raw.hasPrefix("+"), hunkNewRemaining > 0 {
                    append(.add, text: String(raw.dropFirst()), new: newLine)
                    newLine = newLine.map { $0 + 1 }
                    hunkNewRemaining -= 1
                    consumed = true
                } else if (raw.hasPrefix(" ") || raw.isEmpty),
                          hunkOldRemaining > 0, hunkNewRemaining > 0 {
                    let text = raw.hasPrefix(" ") ? String(raw.dropFirst()) : ""
                    append(.context, text: text, old: oldLine, new: newLine)
                    oldLine = oldLine.map { $0 + 1 }
                    newLine = newLine.map { $0 + 1 }
                    hunkOldRemaining -= 1
                    hunkNewRemaining -= 1
                    consumed = true
                }
                if consumed {
                    if hunkOldRemaining == 0 && hunkNewRemaining == 0 { inHunk = false }
                    continue
                }
                // A malformed line does not consume the hunk counts; leave the
                // hunk and treat it as metadata or a new header.
                inHunk = false
                hunkOldRemaining = 0
                hunkNewRemaining = 0
            }

            if raw.hasPrefix("diff --git ") {
                flush()
                started = true
                gitHeaderPending = true
                let path = pathFromGitHeader(raw) ?? fallbackPath
                pendingOldPath = path
                currentPath = path
                continue
            }
            if raw.hasPrefix("--- ") {
                let path = cleanPath(String(raw.dropFirst(4)))
                // A plain multi-file unified diff starts the next file with
                // "--- " after the previous hunk ends. A git header's "--- "
                // belongs to the file opened by "diff --git".
                if !gitHeaderPending && started { flush() }
                if let path {
                    pendingOldPath = path
                    currentPath = path
                }
                continue
            }
            if raw.hasPrefix("+++ ") {
                let path = cleanPath(String(raw.dropFirst(4)))
                if let path {
                    currentPath = path
                } else if let old = pendingOldPath {
                    // "+++ /dev/null": a deleted file keeps its old path.
                    currentPath = old
                }
                started = true
                continue
            }
            if raw.hasPrefix("@@") {
                if !started {
                    started = true
                }
                gitHeaderPending = false
                let numbers = hunkNumbers(raw)
                oldLine = numbers.old
                newLine = numbers.new
                hunkOldRemaining = numbers.oldCount
                hunkNewRemaining = numbers.newCount
                inHunk = hunkOldRemaining > 0 || hunkNewRemaining > 0
                append(.hunk, text: raw)
                continue
            }
            if raw.hasPrefix("+") {
                append(.add, text: String(raw.dropFirst()), new: newLine)
                newLine = newLine.map { $0 + 1 }
                continue
            }
            if raw.hasPrefix("-") {
                append(.remove, text: String(raw.dropFirst()), old: oldLine)
                oldLine = oldLine.map { $0 + 1 }
                continue
            }
            if raw.hasPrefix(" ") {
                append(.context, text: String(raw.dropFirst()), old: oldLine, new: newLine)
                oldLine = oldLine.map { $0 + 1 }
                newLine = newLine.map { $0 + 1 }
                continue
            }
            // Other metadata (index, mode, Binary files differ, …). Keep only
            // when it has visible meaning.
            if raw.hasPrefix("index ") || raw.hasPrefix("new file mode") || raw.hasPrefix("deleted file mode")
                || raw.hasPrefix("old mode") || raw.hasPrefix("new mode") || raw.hasPrefix("Binary files")
                || raw.hasPrefix("similarity index") || raw.hasPrefix("rename from") || raw.hasPrefix("rename to") {
                append(.meta, text: raw)
            }
        }
        flush()
        if files.isEmpty {
            return [DiffFile(path: fallbackPath, lines: [])]
        }
        return files
    }

    private static func cleanPath(_ raw: String) -> String? {
        var path = raw.trimmingCharacters(in: .whitespaces)
        if let tab = path.firstIndex(of: "\t") { path = String(path[..<tab]) }
        if path.hasPrefix("a/") || path.hasPrefix("b/") { path = String(path.dropFirst(2)) }
        path = path.trimmingCharacters(in: CharacterSet(charactersIn: "\""))
        return path.isEmpty || path == "/dev/null" ? nil : path
    }

    private static func pathFromGitHeader(_ raw: String) -> String? {
        // diff --git a/path b/path (paths with spaces are ambiguous; prefer +++).
        let rest = raw.dropFirst("diff --git ".count)
        guard let range = rest.range(of: " b/", options: .backwards) else { return nil }
        let path = rest[range.upperBound...]
        return path.isEmpty ? nil : String(path)
    }

    /// `@@ -old,count +new,count @@` (a missing count means 1).
    private static func hunkNumbers(_ header: String) -> (old: Int?, new: Int?, oldCount: Int, newCount: Int) {
        let parts = header.split(separator: " ")
        var old: Int?
        var new: Int?
        var oldCount = 1
        var newCount = 1
        for part in parts.dropFirst() {
            if old == nil, part.hasPrefix("-") {
                let range = range(part.dropFirst())
                old = range.start
                oldCount = range.count
            } else if new == nil, part.hasPrefix("+") {
                let range = range(part.dropFirst())
                new = range.start
                newCount = range.count
            }
            if old != nil && new != nil { break }
        }
        return (old, new, oldCount, newCount)
    }

    private static func range(_ text: Substring) -> (start: Int?, count: Int) {
        let pieces = text.split(separator: ",", maxSplits: 1, omittingEmptySubsequences: false)
        let start = pieces.first.flatMap { Int($0) }
        let count = pieces.count > 1 ? (Int(pieces[1]) ?? 1) : 1
        return (start, count)
    }
}
