import SwiftUI

/// A line the user tapped in a diff, with its text for a prompt.
struct ReviewLineSelection: Identifiable, Equatable {
    let id = UUID()
    let line: Int
    let text: String
    let path: String?

    var pathLine: String {
        if let path, !path.isEmpty { return "\(path):\(line)" }
        return "line \(line)"
    }
}

/// Reusable unified diff rows with fold/expand and colored adds/removes.
struct UnifiedDiffView: View {
    let unified: String
    let path: String?
    let onSelect: (ReviewLineSelection) -> Void
    @State private var expanded: Set<Int> = []

    var body: some View {
        let rows = ReviewDiffParser.visible(ReviewDiffParser.parse(unified), expanded: expanded)
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                if let info = row.expandInfo {
                    Button {
                        expanded.insert(info.run)
                    } label: {
                        Label("Show \(info.count) lines", systemImage: "chevron.down")
                            .font(.caption.weight(.medium))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 7)
                            .background(Color(uiColor: .secondarySystemBackground))
                    }
                    .buttonStyle(.plain)
                } else {
                    DiffRowView(row: row) {
                        guard let line = row.displayLine else { return }
                        onSelect(ReviewLineSelection(line: line, text: row.text, path: path))
                    }
                }
            }
        }
    }
}

private struct DiffRowView: View {
    let row: DiffRow
    let onTap: () -> Void

    var body: some View {
        switch row {
        case let .hunk(text):
            Text(text)
                .font(.system(.caption2, design: .monospaced))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(uiColor: .tertiarySystemBackground))
        case let .note(text):
            Text(text)
                .font(.system(.caption2, design: .monospaced))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 8)
        case let .meta(text):
            if text.hasPrefix("\\") {
                Text(text).font(.system(.caption2, design: .monospaced)).foregroundStyle(.secondary)
            }
        case .add, .remove, .context:
            Button(action: onTap) {
                HStack(alignment: .top, spacing: 6) {
                    Text(row.displayLine.map(String.init) ?? "")
                        .font(.system(.caption2, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .frame(width: 34, alignment: .trailing)
                    Text(prefix + row.text)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(foreground)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.vertical, 1)
                .padding(.trailing, 8)
                .background(background)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    private var prefix: String {
        switch row {
        case .add: return "+"
        case .remove: return "−"
        default: return " "
        }
    }

    private var foreground: Color {
        switch row {
        case .add: return .green
        case .remove: return .red
        default: return .primary
        }
    }

    private var background: Color {
        switch row {
        case .add: return Color.green.opacity(0.12)
        case .remove: return Color.red.opacity(0.12)
        default: return .clear
        }
    }
}

/// One file's diff, with a floating pager across the changed files.
struct ReviewDiffView: View {
    @ObservedObject var host: HostClient
    let project: ProjectInfo
    let scope: ReviewScope
    let files: [ReviewChange]
    @EnvironmentObject private var links: LinkCoordinator
    @EnvironmentObject private var hosts: HostsModel
    @State private var index: Int
    @State private var diff: ReviewDiff?
    @State private var loading = false
    @State private var error: String?
    @State private var selection: ReviewLineSelection?
    @State private var openedFile: ReviewFileTarget?
    @State private var refreshToken = 0
    @State private var loadToken = 0

    init(host: HostClient, project: ProjectInfo, path: String, scope: ReviewScope, files: [ReviewChange]) {
        self.host = host
        self.project = project
        self.scope = scope
        self.files = files
        _index = State(initialValue: files.firstIndex(where: { $0.path == path }) ?? 0)
    }

    private var current: ReviewChange? {
        files.indices.contains(index) ? files[index] : nil
    }

    private var path: String { current?.path ?? "" }

    var body: some View {
        Group {
            if host.canReview {
                diffBody
            } else {
                ReviewAccessCard(host: host)
                    .padding()
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .navigationTitle(current?.path.split(separator: "/").last.map(String.init) ?? "Diff")
        .navigationBarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom) { if host.canReview { pager } }
        .task(id: "\(path)-\(refreshToken)-\(host.canReview)") {
            if host.canReview { await load() } else { clearReview() }
        }
        .refreshable { if host.canReview { await load() } }
        .onChange(of: host.reviewPolicyEpoch) { _, _ in clearReview() }
        .confirmationDialog(
            selection.map { "Line \($0.line)" } ?? "Line",
            isPresented: Binding(get: { selection != nil }, set: { if !$0 { selection = nil } }),
            titleVisibility: .visible,
            presenting: selection
        ) { line in
            Button("Ask agent") { askAgent(line) }
            Button("Copy \(line.pathLine)") {
                UIPasteboard.general.string = line.pathLine
                links.showToast("Copied \(line.pathLine)")
            }
            Button("View file") {
                if let path = line.path {
                    openedFile = ReviewFileTarget(path: path, line: line.line, mode: .file)
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: { line in
            Text(line.text.trimmingCharacters(in: .whitespaces))
        }
        .navigationDestination(item: $openedFile) { target in
            if host.canReview {
                ReviewFileScreen(
                    host: host,
                    project: project,
                    path: target.path,
                    line: target.line,
                    initialMode: target.mode
                )
            } else {
                ReviewAccessCard(host: host).padding()
            }
        }
    }

    @ViewBuilder private var diffBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                header
                if let error {
                    ReviewErrorCard(text: error) { refreshToken &+= 1 }
                } else if loading && diff == nil {
                    ProgressView("Loading diff…").frame(maxWidth: .infinity).padding(.vertical, 30)
                } else if let diff {
                    if diff.binary {
                        Label("Binary file. Open the file to view it.", systemImage: "doc.zipper")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else if diff.unified.isEmpty {
                        Text("No diff text for this file.").font(.footnote).foregroundStyle(.secondary)
                    } else {
                        UnifiedDiffView(unified: diff.unified, path: diff.path) { line in
                            selection = line
                        }
                        .clipShape(RoundedRectangle(cornerRadius: 10))
                    }
                    if diff.truncated {
                        Text("Diff truncated on the phone.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .padding(.horizontal, 12)
            .padding(.top, 8)
            .padding(.bottom, files.count > 1 ? 60 : 16)
        }
    }

    private func clearReview() {
        loadToken &+= 1
        loading = false
        diff = nil
        error = nil
        selection = nil
        openedFile = nil
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(path)
                    .font(.system(.footnote, design: .monospaced).weight(.semibold))
                    .lineLimit(2)
                    .truncationMode(.middle)
                HStack(spacing: 6) {
                    Text(scope.title)
                    if let diff {
                        if diff.added > 0 { Text("+\(diff.added)").foregroundStyle(.green) }
                        if diff.deleted > 0 { Text("−\(diff.deleted)").foregroundStyle(.red) }
                    }
                }
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
            }
            Spacer(minLength: 4)
            Button {
                refreshToken &+= 1
            } label: {
                Image(systemName: "arrow.clockwise")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("Refresh diff")
        }
        .padding(11)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
    }

    @ViewBuilder private var pager: some View {
        if files.count > 1, let current {
            HStack(spacing: 10) {
                Button {
                    index = max(0, index - 1)
                } label: {
                    Image(systemName: "chevron.left").frame(width: 34, height: 34)
                }
                .disabled(index == 0)
                VStack(spacing: 1) {
                    Text(current.path.split(separator: "/").last.map(String.init) ?? current.path)
                        .font(.caption.weight(.semibold))
                        .lineLimit(1)
                    Text("\(index + 1) of \(files.count)")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                Button {
                    index = min(files.count - 1, index + 1)
                } label: {
                    Image(systemName: "chevron.right").frame(width: 34, height: 34)
                }
                .disabled(index >= files.count - 1)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(.regularMaterial, in: Capsule())
            .overlay(Capsule().strokeBorder(Color.primary.opacity(0.08)))
            .shadow(color: .black.opacity(0.12), radius: 8, y: 3)
            .padding(.horizontal, 24)
            .padding(.bottom, 8)
        }
    }

    private func askAgent(_ line: ReviewLineSelection) {
        let prompt = ReviewPrompt.line(path: line.path ?? path, line: line.line, text: line.text)
        if hosts.askAgent(host: host, projectID: project.id, prompt: prompt) {
            links.showToast("Prompt added to the agent composer.")
        } else {
            UIPasteboard.general.string = prompt
            links.showToast("Ask agent prompt copied.")
        }
    }

    private func load() async {
        guard host.canReview else {
            clearReview()
            return
        }
        let requestedPath = path
        guard !requestedPath.isEmpty else { return }
        loadToken &+= 1
        let token = loadToken
        if diff?.path != requestedPath { diff = nil }
        loading = true
        defer { if token == loadToken { loading = false } }
        do {
            let result = try await host.reviewDiff(
                project: project.id, path: requestedPath, scope: scope
            )
            guard !Task.isCancelled, host.canReview, token == loadToken, requestedPath == path else { return }
            diff = result
            error = nil
        } catch {
            guard !Task.isCancelled, host.canReview, token == loadToken, requestedPath == path else { return }
            diff = nil
            self.error = RemoteError.describe(error)
        }
    }
}

/// Ask agent / Copy text built from a `path:line` and its quoted source.
enum ReviewPrompt {
    static func line(path: String, line: Int, text: String) -> String {
        let quoted = text.trimmingCharacters(in: .whitespaces)
        return "Look at \(path):\(line):\n> \(quoted)"
    }
}
