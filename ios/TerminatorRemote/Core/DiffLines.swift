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
    /// Parses standard `git diff` style unified text. Plain unified text with
    /// no `diff --git` header becomes one file named `fallbackPath`.
    static func parse(_ unified: String, fallbackPath: String = "Diff") -> [DiffFile] {
        if unified.isEmpty { return [DiffFile(path: fallbackPath, lines: [])] }
        var files: [DiffFile] = []
        var currentPath = fallbackPath
        var currentLines: [DiffLine] = []
        var started = false
        var lineID = 0
        var oldLine: Int?
        var newLine: Int?
        var pendingPath: String?

        func flush() {
            if started || !currentLines.isEmpty {
                let display = currentPath.trimmingCharacters(in: .whitespaces)
                files.append(DiffFile(path: display.isEmpty ? fallbackPath : display, lines: currentLines))
            }
            currentLines = []
            lineID = 0
        }

        let rawLines = unified.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        for raw in rawLines {
            // split(omittingEmptySubsequences: false) keeps a trailing empty line.
            if raw.hasPrefix("diff --git ") {
                if started || !currentLines.isEmpty { flush() }
                started = true
                pendingPath = pathFromGitHeader(raw) ?? fallbackPath
                currentPath = pendingPath ?? fallbackPath
                oldLine = nil
                newLine = nil
                continue
            }
            if raw.hasPrefix("+++ ") {
                let path = cleanPath(String(raw.dropFirst(4)))
                if path == "/dev/null" {
                    // A deleted file keeps the old path.
                } else if let path {
                    currentPath = path
                }
                continue
            }
            if raw.hasPrefix("--- ") {
                if currentPath == fallbackPath || pendingPath == nil {
                    let path = cleanPath(String(raw.dropFirst(4)))
                    if let path, path != "/dev/null" {
                        pendingPath = path
                        currentPath = path
                    }
                }
                continue
            }
            if raw.hasPrefix("@@") {
                if !started && currentLines.isEmpty && files.isEmpty {
                    started = true
                }
                let numbers = hunkNumbers(raw)
                oldLine = numbers.old
                newLine = numbers.new
                currentLines.append(DiffLine(id: lineID, kind: .hunk, text: raw, oldLine: nil, newLine: nil))
                lineID += 1
                continue
            }
            if raw.hasPrefix("\\") {
                currentLines.append(DiffLine(id: lineID, kind: .note, text: raw, oldLine: nil, newLine: nil))
                lineID += 1
                continue
            }
            if raw.hasPrefix("+") {
                currentLines.append(DiffLine(id: lineID, kind: .add, text: String(raw.dropFirst()), oldLine: nil, newLine: newLine))
                lineID += 1
                newLine = newLine.map { $0 + 1 }
                continue
            }
            if raw.hasPrefix("-") {
                currentLines.append(DiffLine(id: lineID, kind: .remove, text: String(raw.dropFirst()), oldLine: oldLine, newLine: nil))
                lineID += 1
                oldLine = oldLine.map { $0 + 1 }
                continue
            }
            if raw.hasPrefix(" ") {
                currentLines.append(DiffLine(id: lineID, kind: .context, text: String(raw.dropFirst()), oldLine: oldLine, newLine: newLine))
                lineID += 1
                oldLine = oldLine.map { $0 + 1 }
                newLine = newLine.map { $0 + 1 }
                continue
            }
            // Other metadata (index, mode, Binary files differ, …). Keep only
            // when it has visible meaning.
            if raw.hasPrefix("index ") || raw.hasPrefix("new file mode") || raw.hasPrefix("deleted file mode")
                || raw.hasPrefix("old mode") || raw.hasPrefix("new mode") || raw.hasPrefix("Binary files")
                || raw.hasPrefix("similarity index") || raw.hasPrefix("rename from") || raw.hasPrefix("rename to") {
                currentLines.append(DiffLine(id: lineID, kind: .meta, text: raw, oldLine: nil, newLine: nil))
                lineID += 1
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

    /// `@@ -old,count +new,count @@`
    private static func hunkNumbers(_ header: String) -> (old: Int?, new: Int?) {
        let parts = header.split(separator: " ")
        var old: Int?
        var new: Int?
        for part in parts {
            if part.hasPrefix("-"), let value = Int(part.dropFirst().split(separator: ",").first ?? "") {
                old = value
            } else if part.hasPrefix("+"), let value = Int(part.dropFirst().split(separator: ",").first ?? "") {
                new = value
            }
        }
        return (old, new)
    }
}
