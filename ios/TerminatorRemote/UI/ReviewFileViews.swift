import SwiftUI
import UIKit

enum ReviewFileMode: String, CaseIterable, Identifiable {
    case file = "File"
    case history = "History"
    case blame = "Blame"

    var id: String { rawValue }
}

/// A pushed file view request inside a project's review.
struct ReviewFileTarget: Identifiable, Hashable {
    let id = UUID()
    let path: String
    let line: Int?
    let mode: ReviewFileMode
}

/// One file: preview, History and Blame on the same NavigationStack.
struct ReviewFileScreen: View {
    @ObservedObject var host: HostClient
    let project: ProjectInfo
    let path: String
    /// Full commit hash to read the file at; nil reads the current file.
    let rev: String?
    /// Short hash for the title.
    let revShort: String?
    @EnvironmentObject private var links: LinkCoordinator
    @EnvironmentObject private var hosts: HostsModel
    @State private var mode: ReviewFileMode
    /// The computer could not read the file at `rev`; the current file shows.
    @State private var fellBack = false
    @State private var highlightLine: Int?
    @State private var preview: ReviewPreview?
    @State private var history: [ReviewHistoryEntry] = []
    @State private var historyTruncated = false
    @State private var blame: [ReviewBlameLine] = []
    @State private var blameTruncated = false
    @State private var loading = false
    @State private var error: String?
    @State private var selection: ReviewLineSelection?
    @State private var refreshToken = 0
    @State private var loadToken = 0
    @AppStorage("reviewFileTextSize") private var fontSize = 13.0
    @State private var pinchStart: Double?

    init(
        host: HostClient, project: ProjectInfo, path: String, line: Int?, initialMode: ReviewFileMode,
        rev: String? = nil, revShort: String? = nil
    ) {
        self.host = host
        self.project = project
        self.path = path
        self.rev = rev
        self.revShort = revShort
        _mode = State(initialValue: initialMode)
        _highlightLine = State(initialValue: line)
    }

    var body: some View {
        Group {
            if host.canReview {
                reviewBody
            } else {
                ReviewAccessCard(host: host)
                    .padding()
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .navigationTitle(displayName)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { if host.canReview { toolbarMenu } }
        .task(id: "\(mode.rawValue)-\(refreshToken)-\(host.status)-\(host.canReview)") {
            if host.canReview { await load() } else { clearReview() }
        }
        .onChange(of: host.reviewPolicyEpoch) { _, _ in clearReview() }
        .confirmationDialog(
            selection.map { "\($0.pathLine)" } ?? "Line",
            isPresented: Binding(get: { selection != nil }, set: { if !$0 { selection = nil } }),
            titleVisibility: .visible,
            presenting: selection
        ) { line in
            Button("Ask agent") { askAgent(line) }
            Button("Copy \(line.pathLine)") {
                UIPasteboard.general.string = line.pathLine
                links.showToast("Copied \(line.pathLine)")
            }
            if mode != .file {
                Button("View file") {
                    highlightLine = line.line
                    mode = .file
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: { line in
            Text(line.text.trimmingCharacters(in: .whitespaces))
        }
    }

    @ViewBuilder private var reviewBody: some View {
        VStack(spacing: 0) {
            Picker("View", selection: $mode) {
                ForEach(availableModes) { value in
                    Text(value.rawValue).tag(value)
                }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(Color(uiColor: .systemGroupedBackground))
            content
        }
    }

    private func clearReview() {
        loadToken &+= 1
        loading = false
        preview = nil
        fellBack = false
        history = []
        historyTruncated = false
        blame = []
        blameTruncated = false
        error = nil
        selection = nil
        pinchStart = nil
    }

    private var displayName: String {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        guard let rev, !fellBack else { return name }
        return "\(name) @ \(ReviewRev.short(rev, known: revShort))"
    }

    /// At a commit, Blame would describe the current file, so it is hidden.
    private var availableModes: [ReviewFileMode] {
        rev == nil ? ReviewFileMode.allCases : [.file, .history]
    }

    private var toolbarMenu: some View {
        Menu {
            Button {
                UIPasteboard.general.string = path
                links.showToast("Path copied.")
            } label: { Label("Copy Path", systemImage: "doc.on.doc") }
            if let line = highlightLine {
                Button {
                    UIPasteboard.general.string = "\(path):\(line)"
                    links.showToast("Copied \(path):\(line)")
                } label: { Label("Copy Path:Line", systemImage: "number") }
            }
            ShareLink(item: shareText) { Label("Share", systemImage: "square.and.arrow.up") }
            Button { openInWorkingCopy() } label: {
                Label("Open in Working Copy", systemImage: "arrow.up.forward.app")
            }
            Divider()
            Button { refreshToken &+= 1 } label: { Label("Refresh", systemImage: "arrow.clockwise") }
        } label: {
            Image(systemName: "ellipsis.circle")
        }
        .accessibilityLabel("File actions")
    }

    private var shareText: String {
        if let line = highlightLine { return "\(path):\(line)" }
        return path
    }

    @ViewBuilder private var content: some View {
        if let error {
            ScrollView {
                ReviewErrorCard(text: error) { refreshToken &+= 1 }.padding()
            }
        } else {
            switch mode {
            case .file: fileContent
            case .history: historyContent
            case .blame: blameContent
            }
        }
    }

    @ViewBuilder private var fileContent: some View {
        if loading && preview == nil {
            ProgressView("Loading file…").frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let preview {
            ScrollView([.vertical]) {
                VStack(alignment: .leading, spacing: 0) {
                    if fellBack {
                        Label(
                            "This computer can't open a file at a commit. Showing the current version.",
                            systemImage: "exclamationmark.triangle"
                        )
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .padding(.horizontal, 12)
                        .padding(.bottom, 8)
                    }
                    if preview.binary {
                        binaryPreview(preview)
                    } else {
                        let lines = preview.text.split(separator: "\n", omittingEmptySubsequences: false)
                        ForEach(Array(lines.enumerated()), id: \.offset) { offset, text in
                            let number = offset + 1
                            Button {
                                selection = ReviewLineSelection(line: number, text: String(text), path: path)
                            } label: {
                                HStack(alignment: .top, spacing: 8) {
                                    Text("\(number)")
                                        .font(.system(size: fontSize - 2, design: .monospaced))
                                        .foregroundStyle(.secondary)
                                        .frame(width: 38, alignment: .trailing)
                                    Text(String(text))
                                        .font(.system(size: fontSize, design: .monospaced))
                                        .foregroundStyle(.primary)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                }
                                .padding(.vertical, 1)
                                .padding(.trailing, 10)
                                .background(
                                    highlightLine == number
                                        ? Color.accentColor.opacity(0.16)
                                        : Color.clear
                                )
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    if preview.truncated {
                        Text("Preview truncated (\(ByteCountFormatter.string(fromByteCount: Int64(preview.bytes), countStyle: .file))).")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .padding(12)
                    }
                }
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .simultaneousGesture(
                MagnificationGesture()
                    .onChanged { value in
                        if pinchStart == nil { pinchStart = fontSize }
                        if let start = pinchStart {
                            fontSize = min(28, max(9, start * Double(value)))
                        }
                    }
                    .onEnded { _ in pinchStart = nil }
            )
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder private func binaryPreview(_ preview: ReviewPreview) -> some View {
        if let encoded = preview.base64, let data = Data(base64Encoded: encoded),
           let image = UIImage(data: data)
        {
            Image(uiImage: image)
                .resizable()
                .scaledToFit()
                .frame(maxWidth: .infinity)
                .padding(12)
        } else {
            Label(
                "Binary file (\(ByteCountFormatter.string(fromByteCount: Int64(preview.bytes), countStyle: .file)))",
                systemImage: "doc.zipper"
            )
            .font(.footnote)
            .foregroundStyle(.secondary)
            .padding(20)
        }
    }

    @ViewBuilder private var historyContent: some View {
        if loading && history.isEmpty {
            ProgressView("Loading history…").frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if history.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("No commits touch this file.").font(.footnote).foregroundStyle(.secondary)
                if historyTruncated {
                    Text("History was truncated on the phone.").font(.caption).foregroundStyle(.secondary)
                }
            }
            .padding(20)
        } else {
            ScrollView {
                LazyVStack(spacing: 8) {
                    ForEach(history) { entry in
                        NavigationLink {
                            ReviewCommitScreen(host: host, project: project, hash: entry.hash)
                        } label: {
                            HStack(alignment: .top, spacing: 9) {
                                Image(systemName: "clock.arrow.circlepath").foregroundStyle(.secondary)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(entry.subject)
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(.primary)
                                        .lineLimit(2)
                                    Text("\(entry.author) · \(entry.date) · \(entry.short)")
                                        .font(.caption.monospaced())
                                        .foregroundStyle(.secondary)
                                }
                                Spacer(minLength: 4)
                                Image(systemName: "chevron.right")
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(.tertiary)
                            }
                            .padding(11)
                            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
                        }
                        .buttonStyle(.plain)
                    }
                    if historyTruncated {
                        Text("Only the first \(history.count) commits are shown.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(12)
            }
        }
    }

    @ViewBuilder private var blameContent: some View {
        if loading && blame.isEmpty {
            ProgressView("Loading blame…").frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if blame.isEmpty {
            Text("No blame lines.").font(.footnote).foregroundStyle(.secondary).padding(20)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(blame) { line in
                        Button {
                            selection = ReviewLineSelection(line: line.line, text: line.text, path: path)
                        } label: {
                            HStack(alignment: .top, spacing: 8) {
                                Text("\(line.line)")
                                    .font(.system(.caption2, design: .monospaced))
                                    .foregroundStyle(.secondary)
                                    .frame(width: 34, alignment: .trailing)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text("\(line.short) · \(line.author) · \(line.date)")
                                        .font(.system(.caption2, design: .monospaced))
                                        .foregroundStyle(line.uncommitted ? .orange : .secondary)
                                        .lineLimit(1)
                                    Text(line.text)
                                        .font(.system(size: fontSize, design: .monospaced))
                                        .foregroundStyle(.primary)
                                        .multilineTextAlignment(.leading)
                                }
                                Spacer(minLength: 0)
                            }
                            .padding(.vertical, 4)
                            .padding(.trailing, 8)
                            .background(highlightLine == line.line ? Color.accentColor.opacity(0.14) : Color.clear)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                    if blameTruncated {
                        Text("Blame truncated on the phone.").font(.caption).foregroundStyle(.secondary).padding(12)
                    }
                }
                .padding(.vertical, 6)
            }
        }
    }

    private func askAgent(_ line: ReviewLineSelection) {
        var prompt = ReviewPrompt.line(path: path, line: line.line, text: line.text)
        if let rev, !fellBack {
            prompt = "In commit \(ReviewRev.short(rev, known: revShort)):\n" + prompt
        }
        if hosts.askAgent(host: host, projectID: project.id, prompt: prompt) {
            links.showToast("Prompt added to the agent composer.")
        } else {
            UIPasteboard.general.string = prompt
            links.showToast("Ask agent prompt copied.")
        }
    }

    private func openInWorkingCopy() {
        var components = URLComponents()
        components.scheme = "working-copy"
        components.host = "open"
        var items = [URLQueryItem(name: "path", value: path)]
        if let line = highlightLine { items.append(URLQueryItem(name: "line", value: String(line))) }
        components.queryItems = items
        guard let url = components.url else { return }
        UIApplication.shared.open(url) { [weak links] opened in
            if !opened { links?.showToast("Working Copy is not installed.") }
        }
    }

    private func load() async {
        guard host.canReview else {
            clearReview()
            return
        }
        loadToken &+= 1
        let token = loadToken
        let requestedMode = mode
        loading = true
        defer { if token == loadToken { loading = false } }
        do {
            switch requestedMode {
            case .file:
                if let rev {
                    let result = try await host.reviewPreview(project: project.id, path: path, rev: rev)
                    guard !Task.isCancelled, host.canReview, token == loadToken, mode == requestedMode else { return }
                    preview = result.preview
                    fellBack = !result.atCommit
                } else {
                    let result = try await host.reviewPreview(project: project.id, path: path)
                    guard !Task.isCancelled, host.canReview, token == loadToken, mode == requestedMode else { return }
                    preview = result
                }
            case .history:
                let result = try await host.reviewHistory(project: project.id, path: path)
                guard !Task.isCancelled, host.canReview, token == loadToken, mode == requestedMode else { return }
                history = result.commits
                historyTruncated = result.truncated
            case .blame:
                let result = try await host.reviewBlame(project: project.id, path: path)
                guard !Task.isCancelled, host.canReview, token == loadToken, mode == requestedMode else { return }
                blame = result.lines
                blameTruncated = result.truncated
            }
            guard !Task.isCancelled, host.canReview, token == loadToken, mode == requestedMode else { return }
            error = nil
        } catch {
            guard !Task.isCancelled, host.canReview, token == loadToken, mode == requestedMode else { return }
            self.error = RemoteError.describe(error)
        }
    }
}

private struct CommitFileTarget: Identifiable, Hashable {
    let id = UUID()
    let path: String
    let line: Int?
    let mode: ReviewFileMode
    /// Full commit hash to open the file at.
    let rev: String?
}

/// One commit: message, known chips, changed files and unified diff.
struct ReviewCommitScreen: View {
    @ObservedObject var host: HostClient
    let project: ProjectInfo
    let hash: String
    @EnvironmentObject private var links: LinkCoordinator
    @EnvironmentObject private var hosts: HostsModel
    @State private var commit: ReviewCommit?
    @State private var loading = false
    @State private var error: String?
    @State private var selection: ReviewLineSelection?
    @State private var openedFile: CommitFileTarget?
    @State private var refreshToken = 0
    @State private var loadToken = 0

    var body: some View {
        Group {
            if host.canReview {
                commitBody
            } else {
                ReviewAccessCard(host: host)
                    .padding()
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .navigationTitle(commit?.short ?? String(hash.prefix(8)))
        .navigationBarTitleDisplayMode(.inline)
        .task(id: "\(refreshToken)-\(host.status)-\(host.canReview)") {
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
            Button("Ask agent") {
                let prompt = "Look at commit \(commit?.short ?? hash):\n> \(line.text.trimmingCharacters(in: .whitespaces))"
                if hosts.askAgent(host: host, projectID: project.id, prompt: prompt) {
                    links.showToast("Prompt added to the agent composer.")
                } else {
                    UIPasteboard.general.string = prompt
                    links.showToast("Ask agent prompt copied.")
                }
            }
            Button("Copy line") {
                UIPasteboard.general.string = line.text
                links.showToast("Line copied.")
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
                    line: nil,
                    initialMode: .file,
                    rev: target.rev,
                    revShort: commit?.short
                )
            } else {
                ReviewAccessCard(host: host).padding()
            }
        }
    }

    @ViewBuilder private var commitBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if let error {
                    ReviewErrorCard(text: error) { refreshToken &+= 1 }
                } else if loading && commit == nil {
                    ProgressView("Loading commit…").frame(maxWidth: .infinity).padding(.vertical, 30)
                } else if let commit {
                    header(commit)
                    if !commit.files.isEmpty {
                        fileList(commit.files)
                    }
                    if commit.unified.isEmpty {
                        Text("No diff text for this commit.").font(.footnote).foregroundStyle(.secondary)
                    } else {
                        UnifiedDiffView(unified: commit.unified, path: nil) { line in
                            selection = ReviewLineSelection(line: line.line, text: line.text, path: nil)
                        }
                        .clipShape(RoundedRectangle(cornerRadius: 10))
                    }
                    if commit.truncated {
                        Text("Commit diff truncated on the phone.").font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .padding(12)
        }
    }

    private func clearReview() {
        loadToken &+= 1
        loading = false
        commit = nil
        error = nil
        selection = nil
        openedFile = nil
    }

    private func header(_ commit: ReviewCommit) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(commit.subject).font(.headline)
            Text("\(commit.author) · \(commit.date) · \(commit.short)")
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
            if !commit.message.isEmpty && commit.message != commit.subject {
                Text(commit.message)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            if !commit.chips.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(commit.chips) { chip in
                            Button {
                                if let url = URL(string: chip.url) { links.open(url) }
                            } label: {
                                Text(chip.title.isEmpty ? chip.kind : chip.title)
                                    .font(.caption.weight(.medium))
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 4)
                                    .background(Color.accentColor.opacity(0.12), in: Capsule())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 13))
    }

    private func fileList(_ files: [ReviewChange]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("FILES (\(files.count))")
                .font(.caption2.weight(.bold))
                .foregroundStyle(.secondary)
                .tracking(0.6)
            ForEach(files) { file in
                Button {
                    openedFile = CommitFileTarget(path: file.path, line: nil, mode: .file, rev: commitRev)
                } label: {
                    ReviewChangeRow(change: file)
                }
                .buttonStyle(.plain)
                .accessibilityHint("Opens the file as it was in this commit.")
            }
            Text("Tapping a file opens it as it was in this commit.")
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
        }
    }

    /// The full hash the daemon resolved; older answers fall back to the
    /// requested hash when it is already full.
    private var commitRev: String? {
        if let full = commit?.hash, ReviewRev.isFullHash(full) { return full }
        return ReviewRev.isFullHash(hash) ? hash : nil
    }

    private func load() async {
        guard host.canReview else {
            clearReview()
            return
        }
        loadToken &+= 1
        let token = loadToken
        let requestedHash = hash
        loading = true
        defer { if token == loadToken { loading = false } }
        do {
            let result = try await host.reviewCommit(project: project.id, hash: requestedHash)
            guard !Task.isCancelled, host.canReview, token == loadToken, requestedHash == hash else { return }
            commit = result
            error = nil
        } catch {
            guard !Task.isCancelled, host.canReview, token == loadToken, requestedHash == hash else { return }
            self.error = RemoteError.describe(error)
        }
    }
}
