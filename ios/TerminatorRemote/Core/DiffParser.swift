import Foundation

/// One parsed line of a unified diff.
enum DiffRow: Equatable {
    case add(old: Int?, new: Int, text: String)
    case remove(old: Int, new: Int?, text: String)
    case context(run: Int, index: Int, total: Int, old: Int, new: Int, text: String)
    case hunk(String)
    case meta(String)
    case note(String)

    var isChange: Bool {
        switch self {
        case .add, .remove: return true
        default: return false
        }
    }

    var text: String {
        switch self {
        case let .add(_, _, text), let .remove(_, _, text), let .context(_, _, _, _, _, text),
             let .hunk(text), let .meta(text), let .note(text):
            return text
        }
    }

    var oldLine: Int? {
        switch self {
        case let .remove(old, _, _), let .context(_, _, _, old, _, _): return old
        case let .add(old, _, _): return old
        default: return nil
        }
    }

    var newLine: Int? {
        switch self {
        case let .add(_, new, _), let .context(_, _, _, _, new, _): return new
        case let .remove(_, new, _): return new
        default: return nil
        }
    }

    /// The number shown in the line gutter; additions use the new line.
    var displayLine: Int? {
        if case let .add(_, new, _) = self { return new }
        if case let .remove(old, _, _) = self { return old }
        return newLine ?? oldLine
    }
}

/// Parses `git diff` output with 3 lines of context. Consecutive context
/// runs longer than 6 become foldable with "Show N lines".
enum ReviewDiffParser {
    static let foldThreshold = 6
    static let keepEdges = 3

    static func parse(_ unified: String) -> [DiffRow] {
        var rows: [DiffRow] = []
        var oldLine = 0
        var newLine = 0
        var oldLeft = 0
        var newLeft = 0
        var runId = 0
        var runStartIndex: Int?
        var runTotal = 0
        var lines = unified.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        if lines.last == "" { lines.removeLast() }

        func closeRun() {
            guard runStartIndex != nil else { return }
            if runTotal > foldThreshold {
                for offset in 0..<runTotal {
                    let row = rows[rows.count - runTotal + offset]
                    if case let .context(_, _, _, old, new, text) = row {
                        rows[rows.count - runTotal + offset] = .context(
                            run: runId, index: offset, total: runTotal, old: old, new: new, text: text
                        )
                    }
                }
                runId += 1
            }
            runStartIndex = nil
            runTotal = 0
        }

        func metaLine(_ line: String) -> Bool {
            line.hasPrefix("diff --git") || line.hasPrefix("diff --cc")
                || line.hasPrefix("index ") || line.hasPrefix("new file")
                || line.hasPrefix("deleted file") || line.hasPrefix("similarity ")
                || line.hasPrefix("rename ") || line.hasPrefix("old mode")
                || line.hasPrefix("new mode") || line.hasPrefix("Binary files ")
        }

        for line in lines {
            let inHunk = oldLeft > 0 || newLeft > 0
            if line.hasPrefix("@@") {
                closeRun()
                if let header = parseHunk(line) {
                    oldLine = header.oldStart
                    newLine = header.newStart
                    oldLeft = header.oldCount
                    newLeft = header.newCount
                } else {
                    oldLeft = 0
                    newLeft = 0
                }
                rows.append(.hunk(line))
            } else if line.hasPrefix("\\") && inHunk {
                rows.append(.note(line))
            } else if !inHunk && (line.hasPrefix("+++") || line.hasPrefix("---") || metaLine(line)) {
                closeRun()
                rows.append(.meta(line))
            } else if line.hasPrefix("+") {
                closeRun()
                let text = String(line.dropFirst())
                rows.append(.add(old: nil, new: newLine, text: text))
                newLine += 1
                newLeft = max(0, newLeft - 1)
            } else if line.hasPrefix("-") {
                closeRun()
                let text = String(line.dropFirst())
                rows.append(.remove(old: oldLine, new: nil, text: text))
                oldLine += 1
                oldLeft = max(0, oldLeft - 1)
            } else if line.hasPrefix(" ") {
                let text = String(line.dropFirst())
                if runStartIndex == nil { runStartIndex = rows.count }
                rows.append(.context(
                    run: -1, index: runTotal, total: 0, old: oldLine, new: newLine, text: text
                ))
                runTotal += 1
                oldLine += 1
                newLine += 1
                oldLeft = max(0, oldLeft - 1)
                newLeft = max(0, newLeft - 1)
            } else if line.hasPrefix("\\") {
                closeRun()
                rows.append(.note(line))
            } else {
                closeRun()
                rows.append(.meta(line))
                oldLeft = 0
                newLeft = 0
            }
        }
        closeRun()
        return rows
    }

    static func parseHunk(_ line: String) -> (oldStart: Int, oldCount: Int, newStart: Int, newCount: Int)? {
        let parts = line.split(separator: " ")
        guard parts.count >= 3, parts[0] == "@@", parts[1].hasPrefix("-"), parts[2].hasPrefix("+") else {
            return nil
        }
        func range(_ token: Substring) -> (Int, Int)? {
            let pieces = token.dropFirst().split(separator: ",", omittingEmptySubsequences: false)
            guard let first = pieces.first.flatMap({ Int($0) }) else { return nil }
            guard pieces.count > 1 else { return (first, 1) }
            guard let count = Int(pieces[1]) else { return nil }
            return (first, count)
        }
        guard let old = range(parts[1]), let new = range(parts[2]) else { return nil }
        return (old.0, old.1, new.0, new.1)
    }

    /// Rows to show: fold long context runs unless their run id is expanded.
    static func visible(_ rows: [DiffRow], expanded: Set<Int>) -> [DiffRow] {
        var out: [DiffRow] = []
        var hiddenRuns: Set<Int> = []
        for row in rows {
            if case let .context(run, index, total, _, _, _) = row, run >= 0, total > foldThreshold {
                if expanded.contains(run) {
                    out.append(row)
                } else {
                    let hidden = index >= keepEdges && index < total - keepEdges
                    if hidden {
                        if hiddenRuns.insert(run).inserted {
                            let count = total - 2 * keepEdges
                            out.append(.meta("show:\(run):\(count)"))
                        }
                    } else {
                        out.append(row)
                    }
                }
            } else {
                out.append(row)
            }
        }
        return out
    }
}

extension DiffRow {
    /// An expand marker encoded in `.meta` by `DiffParser.visible`.
    var expandInfo: (run: Int, count: Int)? {
        guard case let .meta(text) = self, text.hasPrefix("show:") else { return nil }
        let parts = text.split(separator: ":")
        guard parts.count == 3, let run = Int(parts[1]), let count = Int(parts[2]) else { return nil }
        return (run, count)
    }
}
