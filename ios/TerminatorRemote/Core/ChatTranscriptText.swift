import Foundation

/// The chat as one Markdown text, for Copy All Text: full history even when the terminal
/// app uses the alternate screen, without the chat bubble layout.
enum ChatTranscriptText {
    static func text(_ turns: [ChatTurn]) -> String {
        var blocks: [String] = []
        for turn in turns {
            switch turn.role {
            case "user":
                if let text = cleaned(turn.text) { blocks.append("**You**\n\(text)") }
            case "assistant":
                if let text = cleaned(turn.text) { blocks.append(text) }
            case "tool":
                if let tool = turn.tool {
                    var line = "Tool \(tool.name)"
                    if let summary = tool.summary, !summary.isEmpty { line += ": \(summary)" }
                    if tool.error == true { line += " (failed)" }
                    blocks.append(line)
                }
            case "diff":
                if let path = turn.path, !path.isEmpty { blocks.append("Diff: \(path)") }
            case "thinking":
                break
            default:
                if let text = cleaned(turn.text) { blocks.append(text) }
            }
        }
        return blocks.joined(separator: "\n\n")
    }

    private static func cleaned(_ text: String?) -> String? {
        let value = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return value.isEmpty ? nil : value
    }
}
