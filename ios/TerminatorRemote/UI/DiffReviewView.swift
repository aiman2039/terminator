import SwiftUI
import UIKit

/// Read-only colored diff review. It only shows text the computer sent and
/// never changes Git state: file cards, line colors with `+`/`-` markers,
/// horizontal scroll, text selection and Copy.
struct DiffReviewView: View {
    let files: [DiffFile]
    var title = "Review"
    @State private var copied = false

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Theme.Spacing.medium) {
                if files.allSatisfy({ $0.lines.isEmpty }) {
                    EmptyStateView(
                        icon: "doc.text",
                        title: "No diff text",
                        message: "The computer sent no diff lines for this change."
                    )
                } else {
                    ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                        DiffFileCard(file: file)
                    }
                    Text("Read only. This review does not change files or Git.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                        .padding(.horizontal, 4)
                }
            }
            .padding(Theme.Spacing.large)
        }
        .background(Theme.groupedBackground)
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !files.allSatisfy({ $0.lines.isEmpty }) {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        copyAll()
                    } label: {
                        Label(copied ? "Copied" : "Copy all", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    .accessibilityHint("Copies the whole diff text.")
                }
            }
        }
    }

    private func copyAll() {
        let text = files.map { file in
            let header = "--- \(file.path)\n"
            let body = file.lines.map { line in
                switch line.kind {
                case .add: return "+" + line.text
                case .remove: return "-" + line.text
                case .context: return " " + line.text
                default: return line.text
                }
            }.joined(separator: "\n")
            return header + body
        }.joined(separator: "\n\n")
        UIPasteboard.general.string = text
        copied = true
        Announce.say("Diff copied.")
    }
}

/// One file inside a review as a card with a header and colored lines.
struct DiffFileCard: View {
    let file: DiffFile
    @State private var copied = false

    var body: some View {
        Card(padding: 0) {
            VStack(alignment: .leading, spacing: 0) {
                header
                Divider().overlay(Theme.separator)
                if file.lines.isEmpty {
                    Text("No diff text for this file.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                        .padding(Theme.Spacing.medium)
                } else {
                    ScrollView(.horizontal, showsIndicators: true) {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(file.lines) { line in
                                DiffLineRow(line: line)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .background(Theme.codeBackground)
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "doc.text")
                    .foregroundStyle(Theme.textSecondary)
                    .accessibilityHidden(true)
                Text(file.path)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
                Spacer(minLength: 4)
                Button {
                    UIPasteboard.general.string = file.path
                    copied = true
                    Announce.say("File path copied.")
                } label: {
                    Image(systemName: copied ? "checkmark" : "doc.on.doc")
                        .font(.subheadline)
                        .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableButtonStyle())
                .foregroundStyle(Theme.accent)
                .accessibilityLabel(copied ? "Path copied" : "Copy file path")
            }
            HStack(spacing: 6) {
                if file.added > 0 {
                    StatusBadge(text: "\(file.added) added", icon: "plus", tone: .success)
                }
                if file.removed > 0 {
                    StatusBadge(text: "\(file.removed) removed", icon: "minus", tone: .danger)
                }
                if file.added == 0 && file.removed == 0 {
                    StatusBadge(text: "No line changes", icon: "equal", tone: .neutral)
                }
                Spacer()
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
    }
}

private struct DiffLineRow: View {
    let line: DiffLine
    @ScaledMetric(relativeTo: .caption2) private var numberWidth: CGFloat = 34
    @ScaledMetric(relativeTo: .caption) private var markerWidth: CGFloat = 16

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            Text(line.oldLine.map(String.init) ?? "")
                .font(.themeMono(.caption2))
                .foregroundStyle(Theme.textTertiary)
                .frame(width: numberWidth, alignment: .trailing)
            Text(line.newLine.map(String.init) ?? "")
                .font(.themeMono(.caption2))
                .foregroundStyle(Theme.textTertiary)
                .frame(width: numberWidth, alignment: .trailing)
                .padding(.trailing, 6)
            Text(marker)
                .font(.themeMono(.caption, weight: .semibold))
                .foregroundStyle(foreground)
                .frame(width: markerWidth, alignment: .center)
                .accessibilityHidden(true)
            Text(line.text.isEmpty ? " " : line.text)
                .font(.themeMono(.caption))
                .foregroundStyle(foreground)
                .fixedSize(horizontal: true, vertical: false)
                .textSelection(.enabled)
                .padding(.trailing, 12)
        }
        .padding(.vertical, 1)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(background)
        .contextMenu {
            Button {
                UIPasteboard.general.string = copyText
                Announce.say("Line copied.")
            } label: {
                Label("Copy line", systemImage: "doc.on.doc")
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityText)
    }

    private var marker: String {
        switch line.kind {
        case .add: return "+"
        case .remove: return "-"
        case .hunk: return "@"
        case .note: return "\\"
        default: return " "
        }
    }

    private var copyText: String {
        switch line.kind {
        case .add, .remove, .context:
            return line.text
        default:
            return line.text
        }
    }

    private var foreground: Color {
        switch line.kind {
        case .add: return Theme.diffAddedText
        case .remove: return Theme.diffRemovedText
        case .hunk, .meta, .note: return Theme.textSecondary
        case .context: return Theme.textPrimary
        }
    }

    private var background: Color {
        switch line.kind {
        case .add: return Theme.diffAddedBackground
        case .remove: return Theme.diffRemovedBackground
        case .hunk: return Theme.diffHunkBackground
        default: return Color.clear
        }
    }

    private var accessibilityText: String {
        switch line.kind {
        case .add:
            let number = line.newLine.map { " \($0)" } ?? ""
            return "Added line\(number): \(line.text)"
        case .remove:
            let number = line.oldLine.map { " \($0)" } ?? ""
            return "Removed line\(number): \(line.text)"
        case .context:
            return "Line: \(line.text)"
        case .hunk:
            return "Section: \(line.text)"
        case .meta, .note:
            return line.text
        }
    }
}

/// A compact diff card inside a chat turn. The full diff opens in a read-only
/// review sheet (no Git actions).
struct DiffSummaryCard: View {
    let path: String
    let unified: String
    @State private var showReview = false

    private var files: [DiffFile] {
        DiffParser.parse(unified, fallbackPath: path.isEmpty ? "Diff" : path)
    }

    private var added: Int { files.reduce(0) { $0 + $1.added } }
    private var removed: Int { files.reduce(0) { $0 + $1.removed } }

    var body: some View {
        Card(padding: 12) {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "doc.text")
                        .foregroundStyle(Theme.info)
                        .accessibilityHidden(true)
                    Text(files.first?.path ?? path)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                        .lineLimit(2)
                        .truncationMode(.middle)
                    Spacer(minLength: 4)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 6) {
                        counts
                        Spacer(minLength: 4)
                        reviewButton
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        counts
                        reviewButton
                    }
                }
            }
        }
        .contextMenu {
            Button { showReview = true } label: { Label("Review", systemImage: "doc.text.magnifyingglass") }
            Button {
                UIPasteboard.general.string = unified
                Announce.say("Diff copied.")
            } label: {
                Label("Copy diff", systemImage: "doc.on.doc")
            }
        }
        .sheet(isPresented: $showReview) {
            ReviewSheet(files: files)
        }
    }

    @ViewBuilder private var counts: some View {
        if added > 0 {
            StatusBadge(text: "\(added) added", icon: "plus", tone: .success)
        }
        if removed > 0 {
            StatusBadge(text: "\(removed) removed", icon: "minus", tone: .danger)
        }
    }

    private var reviewButton: some View {
        Button("Review") { showReview = true }
            .buttonStyle(SecondaryButtonStyle())
            .accessibilityHint("Opens the read-only diff review.")
    }
}

/// Sheet wrapper for a read-only review.
struct ReviewSheet: View {
    let files: [DiffFile]
    var title = "Review"
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            DiffReviewView(files: files, title: title)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { dismiss() }
                            .frame(minHeight: Theme.tapTarget)
                    }
                }
        }
    }
}
