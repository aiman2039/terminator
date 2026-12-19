import SwiftUI

/// Why review is not available for this project or this iPhone.
struct ReviewAccessCard: View {
    let host: HostClient

    private var text: String {
        if !ManagedPolicy.load().allowsTerminal {
            return "Your organization turned off terminal access on this iPhone."
        }
        if !host.reviewCapability {
            return "Review is off. Turn on Settings → Notifications → iPhone app → Allow terminal access on the computer."
        }
        if host.hostsInfo?.canView != true {
            return "Review needs View or Full control for this iPhone. Change the scope on the computer."
        }
        return "Review is not available."
    }

    private var icon: String {
        if !ManagedPolicy.load().allowsTerminal || !host.reviewCapability { return "lock" }
        if host.hostsInfo?.canView != true { return "eye.slash" }
        return "exclamationmark.triangle"
    }

    var body: some View {
        Label(text, systemImage: icon)
            .font(.footnote)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
    }
}

/// Changes tab: Uncommitted / Staged / Branch scopes and file rows.
struct ReviewChangesView: View {
    @ObservedObject var host: HostClient
    let project: ProjectInfo
    @EnvironmentObject private var links: LinkCoordinator
    @State private var scope: ReviewScope = .unstaged
    @State private var summary: ReviewSummary?
    @State private var changes: [ReviewChange] = []
    @State private var changesTruncated = false
    @State private var loading = false
    @State private var error: String?
    @State private var refreshToken = 0
    @State private var loadToken = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !host.canReview {
                ReviewAccessCard(host: host)
            } else {
                summaryHeader
                Picker("Changes", selection: $scope) {
                    ForEach(ReviewScope.allCases, id: \.self) { value in
                        Text(scopeLabel(value)).tag(value)
                    }
                }
                .pickerStyle(.segmented)
                .onChange(of: scope) { _, _ in Task { await load() } }
                content
            }
        }
        .task(id: "\(host.status)-\(refreshToken)-\(host.canReview)") {
            if host.canReview { await load() } else { clearReview() }
        }
        .onChange(of: host.reviewPolicyEpoch) { _, _ in clearReview() }
        .refreshable { if host.canReview { await load() } }
    }

    private var summaryHeader: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "arrow.triangle.branch")
                    .foregroundStyle(.secondary)
                Text(summary?.branch ?? "…")
                    .font(.subheadline.weight(.semibold))
                    .lineLimit(1)
                Spacer()
                Button {
                    refreshToken &+= 1
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Refresh review")
            }
            if let summary {
                HStack(spacing: 8) {
                    if let head = summary.head {
                        Text("HEAD \(head)")
                    }
                    if let base = summary.base {
                        Text("base \(base)")
                    }
                    Spacer()
                    Text("+\(addedTotal)/−\(deletedTotal)")
                        .foregroundStyle(.secondary)
                }
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
                if !summary.chips.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(summary.chips) { chip in
                                Button {
                                    if let url = URL(string: chip.url) { links.open(url) }
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: chip.kind == "issue" ? "exclamationmark.circle" : "arrow.triangle.pull")
                                        Text(chip.title.isEmpty ? chip.kind : chip.title)
                                            .lineLimit(1)
                                    }
                                    .font(.caption.weight(.medium))
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 5)
                                    .background(Color.accentColor.opacity(0.12), in: Capsule())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
            }
        }
        .padding(12)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 13))
    }

    private var addedTotal: Int {
        changes.reduce(0) { $0 + ($1.added ?? 0) }
    }

    private var deletedTotal: Int {
        changes.reduce(0) { $0 + ($1.deleted ?? 0) }
    }

    @ViewBuilder private var content: some View {
        if let error {
            ReviewErrorCard(text: error) {
                refreshToken &+= 1
            }
        } else if loading && changes.isEmpty {
            ProgressView("Loading changes…")
                .frame(maxWidth: .infinity)
                .padding(.vertical, 30)
        } else if changes.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("No \(scope.title.lowercased()) changes.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                if changesTruncated {
                    Text("Some changes were omitted because their paths are too long or invalid.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
        } else {
            VStack(spacing: 8) {
                ForEach(changes) { change in
                    NavigationLink {
                        ReviewDiffView(
                            host: host,
                            project: project,
                            path: change.path,
                            scope: scope,
                            files: changes
                        )
                    } label: {
                        ReviewChangeRow(change: change)
                    }
                    .buttonStyle(.plain)
                }
                if changesTruncated {
                    Text("Only the first \(changes.count) changes are shown.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    private func scopeLabel(_ value: ReviewScope) -> String {
        guard let summary else { return value.title }
        let count: Int
        switch value {
        case .unstaged: count = summary.unstaged
        case .staged: count = summary.staged
        case .branch: count = summary.branchChanges
        }
        return "\(value.title) \(count)"
    }

    private func clearReview() {
        loadToken &+= 1
        loading = false
        summary = nil
        changes = []
        changesTruncated = false
        error = nil
    }

    private func load() async {
        guard host.canReview else {
            clearReview()
            return
        }
        loadToken &+= 1
        let token = loadToken
        let requestedScope = scope
        loading = true
        defer { if token == loadToken { loading = false } }
        do {
            async let summaryTask = host.reviewSummary(project: project.id)
            async let changesTask = host.reviewChanges(project: project.id, scope: requestedScope)
            let (newSummary, newChanges) = try await (summaryTask, changesTask)
            guard !Task.isCancelled, host.canReview, token == loadToken, requestedScope == scope else { return }
            summary = newSummary
            changes = newChanges.changes
            changesTruncated = newChanges.truncated
            error = nil
        } catch {
            guard !Task.isCancelled, host.canReview, token == loadToken, requestedScope == scope else { return }
            self.error = RemoteError.describe(error)
        }
    }
}

struct ReviewChangeRow: View {
    let change: ReviewChange

    var body: some View {
        HStack(spacing: 9) {
            Text(change.statusLetter)
                .font(.system(.caption, design: .monospaced).weight(.bold))
                .foregroundStyle(statusColor)
                .frame(width: 18)
            Text(change.path)
                .font(.system(.footnote, design: .monospaced))
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 4)
            if let added = change.added, added > 0 {
                Text("+\(added)").foregroundStyle(.green)
            }
            if let deleted = change.deleted, deleted > 0 {
                Text("−\(deleted)").foregroundStyle(.red)
            }
            Image(systemName: "chevron.right")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.tertiary)
        }
        .font(.caption.monospaced())
        .padding(.horizontal, 11)
        .padding(.vertical, 10)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 11))
    }

    private var statusColor: Color {
        if change.isConflict { return .orange }
        switch change.statusLetter {
        case "A": return .green
        case "D": return .red
        case "M": return .blue
        case "R", "C": return .purple
        case "U", "?": return .teal
        default: return .secondary
        }
    }
}

/// Files tab: directory browsing and file name search.
struct ReviewFilesView: View {
    @ObservedObject var host: HostClient
    let project: ProjectInfo
    @State private var path = ""
    @State private var entries: [ReviewTreeEntry] = []
    @State private var truncated = false
    @State private var query = ""
    @State private var search: ReviewSearchResult?
    @State private var loading = false
    @State private var error: String?
    @State private var opened: ReviewFileTarget?
    @State private var refreshToken = 0
    @State private var treeToken = 0
    @State private var searchToken = 0

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !host.canReview {
                ReviewAccessCard(host: host)
            } else {
                searchBar
                if let search {
                    searchResults(search)
                } else {
                    treeHeader
                    treeContent
                }
            }
        }
        .task(id: "\(host.status)-\(refreshToken)-\(path)-\(host.canReview)") {
            if host.canReview && trimmedQuery.isEmpty {
                await loadTree()
            } else if !host.canReview {
                clearReview()
            }
        }
        .task(id: "\(trimmedQuery)-\(host.canReview)") {
            guard host.canReview else {
                clearReview()
                return
            }
            searchToken &+= 1
            let token = searchToken
            let value = trimmedQuery
            if value.isEmpty {
                search = nil
                await loadTree()
                return
            }
            treeToken &+= 1
            loading = false
            if search?.query != value { search = nil }
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled, token == searchToken, value == trimmedQuery else { return }
            await runSearch(value, token: token)
        }
        .refreshable {
            if host.canReview {
                if trimmedQuery.isEmpty {
                    await loadTree()
                } else {
                    searchToken &+= 1
                    let token = searchToken
                    await runSearch(trimmedQuery, token: token)
                }
            }
        }
        .onChange(of: host.reviewPolicyEpoch) { _, _ in clearReview() }
        .navigationDestination(item: $opened) { target in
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

    private func open(_ target: ReviewFileTarget) {
        guard host.canReview else {
            opened = nil
            return
        }
        opened = target
    }

    private func clearReview() {
        treeToken &+= 1
        searchToken &+= 1
        loading = false
        path = ""
        query = ""
        entries = []
        truncated = false
        search = nil
        error = nil
        opened = nil
    }

    private var searchBar: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Find file", text: $query)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .font(.subheadline)
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 10))
    }

    private var treeHeader: some View {
        HStack(spacing: 8) {
            if !path.isEmpty {
                Button {
                    path = parent(of: path)
                } label: {
                    Image(systemName: "chevron.left")
                }
                .buttonStyle(.borderless)
            }
            Text(path.isEmpty ? project.name : path)
                .font(.system(.footnote, design: .monospaced))
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer()
            Button {
                refreshToken &+= 1
            } label: {
                Image(systemName: "arrow.clockwise")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("Refresh files")
        }
        .padding(.horizontal, 2)
    }

    @ViewBuilder private var treeContent: some View {
        if let error {
            ReviewErrorCard(text: error) { refreshToken &+= 1 }
        } else if loading && entries.isEmpty {
            ProgressView("Loading files…").frame(maxWidth: .infinity).padding(.vertical, 30)
        } else if entries.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("This folder has no listed files.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                if truncated {
                    Text("Some entries were omitted because their paths are too long or invalid.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
        } else {
            LazyVStack(spacing: 6) {
                ForEach(entries) { entry in
                    if entry.directory {
                        Button {
                            path = entry.path
                        } label: {
                            treeRow(entry)
                        }
                        .buttonStyle(.plain)
                    } else {
                        Button {
                            open(ReviewFileTarget(path: entry.path, line: nil, mode: .file))
                        } label: {
                            treeRow(entry)
                        }
                        .buttonStyle(.plain)
                    }
                }
                if truncated {
                    Text("Only the first entries are shown.").font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func treeRow(_ entry: ReviewTreeEntry) -> some View {
        HStack(spacing: 9) {
            Image(systemName: entry.directory ? "folder.fill" : "doc.text")
                .foregroundStyle(entry.directory ? Color.accentColor : Color.secondary)
                .frame(width: 20)
            Text(entry.name)
                .font(.system(.footnote, design: .monospaced))
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 4)
            if entry.directory {
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
            } else if let bytes = entry.bytes {
                Text(ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file))
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 11))
    }

    private func searchResults(_ result: ReviewSearchResult) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(result.paths.isEmpty ? "No files match “\(result.query)”." : "\(result.paths.count) file\(result.paths.count == 1 ? "" : "s")")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                if result.truncated { Text("truncated").font(.caption2).foregroundStyle(.secondary) }
            }
            if result.paths.isEmpty && result.truncated {
                Text("Some files were omitted because their paths are too long or invalid.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            LazyVStack(spacing: 6) {
                ForEach(result.paths, id: \.self) { item in
                    Button {
                        open(ReviewFileTarget(path: item, line: nil, mode: .file))
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "doc.text").foregroundStyle(.secondary)
                            Text(item)
                                .font(.system(.footnote, design: .monospaced))
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Spacer(minLength: 4)
                        }
                        .padding(.horizontal, 11)
                        .padding(.vertical, 9)
                        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 11))
                    }
                    .buttonStyle(.plain)
                    .contextMenu {
                        Button {
                            open(ReviewFileTarget(path: item, line: nil, mode: .history))
                        } label: { Label("History", systemImage: "clock.arrow.circlepath") }
                        Button {
                            open(ReviewFileTarget(path: item, line: nil, mode: .blame))
                        } label: { Label("Blame", systemImage: "person.text.rectangle") }
                    }
                }
            }
        }
    }

    private func parent(of path: String) -> String {
        guard let index = path.lastIndex(of: "/") else { return "" }
        return String(path[..<index])
    }

    private func loadTree() async {
        guard host.canReview else {
            clearReview()
            return
        }
        treeToken &+= 1
        let token = treeToken
        let requestedPath = path
        loading = true
        defer { if token == treeToken { loading = false } }
        do {
            let result = try await host.reviewTree(project: project.id, path: requestedPath)
            guard !Task.isCancelled, host.canReview, token == treeToken, requestedPath == path else { return }
            entries = result.entries
            truncated = result.truncated
            error = nil
        } catch {
            guard !Task.isCancelled, host.canReview, token == treeToken, requestedPath == path else { return }
            self.error = RemoteError.describe(error)
        }
    }

    private func runSearch(_ value: String, token: Int) async {
        guard host.canReview else {
            clearReview()
            return
        }
        do {
            let result = try await host.reviewSearch(project: project.id, query: value)
            guard !Task.isCancelled, host.canReview, token == searchToken, value == trimmedQuery else { return }
            search = result
            error = nil
        } catch {
            guard !Task.isCancelled, host.canReview, token == searchToken, value == trimmedQuery else { return }
            search = nil
            self.error = RemoteError.describe(error)
        }
    }
}

struct ReviewErrorCard: View {
    let text: String
    let retry: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(text, systemImage: "exclamationmark.triangle")
                .font(.footnote)
                .foregroundStyle(.secondary)
            Button("Refresh", action: retry)
                .buttonStyle(.bordered)
                .controlSize(.small)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
    }
}
