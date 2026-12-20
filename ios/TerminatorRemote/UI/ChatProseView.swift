import SwiftUI

/// Splits assistant prose from fenced code so the chat renders code in a
/// monospaced block and the rest as readable markdown-inline text.
struct ChatProseSegment: Identifiable {
    enum Kind { case prose, code }

    let id = UUID()
    let kind: Kind
    let text: String
}

enum ChatProse {
    static func segments(_ text: String) -> [ChatProseSegment] {
        var result: [ChatProseSegment] = []
        var prose: [String] = []
        var code: [String]?
        func flushProse() {
            let joined = prose.joined(separator: "\n")
            if !joined.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                result.append(ChatProseSegment(kind: .prose, text: joined))
            }
            prose = []
        }
        func flushCode() {
            guard let lines = code else { return }
            result.append(ChatProseSegment(kind: .code, text: lines.joined(separator: "\n")))
            code = nil
        }
        for line in text.components(separatedBy: "\n") {
            if line.hasPrefix("```") {
                if code != nil {
                    flushCode()
                } else {
                    flushProse()
                    code = []
                }
            } else if code != nil {
                code?.append(line)
            } else {
                prose.append(line)
            }
        }
        if code != nil { flushCode() }
        flushProse()
        return result
    }
}

struct ChatProseView: View {
    let text: String
    let project: String?
    let room: String?

    var body: some View {
        let segments = ChatProse.segments(text)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(segments) { segment in
                switch segment.kind {
                case .prose:
                    Text(LinkText.attributed(segment.text, project: project, room: room))
                        .font(.body)
                        .foregroundStyle(Theme.textPrimary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                case .code:
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(segment.text)
                            .font(.themeMono(.caption))
                            .foregroundStyle(Theme.textPrimary)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .background(
                        Theme.codeBackground,
                        in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
                    )
                }
            }
        }
    }
}
