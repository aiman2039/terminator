import Foundation

enum ReviewCapability {
    static let review = "remote-review-v1"
    static let auth = "remote-review-auth-v1"
}

/// Which changes a review request reads.
enum ReviewScope: String, CaseIterable, Codable, Hashable {
    case unstaged
    case staged
    case branch

    var title: String {
        switch self {
        case .unstaged: return "Uncommitted"
        case .staged: return "Staged"
        case .branch: return "Branch"
        }
    }
}

struct ReviewChip: Decodable, Hashable, Identifiable {
    let kind: String
    let number: UInt64?
    let title: String
    let url: String
    let state: String?

    var id: String { "\(kind):\(number ?? 0):\(url)" }

    private enum Keys: String, CodingKey { case kind, number, title, url, state }

    init(kind: String, number: UInt64?, title: String, url: String, state: String? = nil) {
        self.kind = kind
        self.number = number
        self.title = title
        self.url = url
        self.state = state
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "issue"
        number = try c.decodeIfPresent(UInt64.self, forKey: .number)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        url = try c.decodeIfPresent(String.self, forKey: .url) ?? ""
        state = try c.decodeIfPresent(String.self, forKey: .state)
    }
}

struct ReviewSummary: Decodable, Equatable {
    let project: String
    let name: String
    let remote: Bool
    let branch: String
    let head: String?
    let base: String?
    let unstaged: Int
    let staged: Int
    let branchChanges: Int
    let chips: [ReviewChip]

    private enum CodingKeys: String, CodingKey {
        case project, name, remote, branch, head, base, unstaged, staged, chips
        case branchChanges = "branch_changes"
    }

    init(
        project: String, name: String, remote: Bool = false, branch: String, head: String? = nil,
        base: String? = nil, unstaged: Int = 0, staged: Int = 0, branchChanges: Int = 0,
        chips: [ReviewChip] = []
    ) {
        self.project = project
        self.name = name
        self.remote = remote
        self.branch = branch
        self.head = head
        self.base = base
        self.unstaged = unstaged
        self.staged = staged
        self.branchChanges = branchChanges
        self.chips = chips
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        project = try c.decodeIfPresent(String.self, forKey: .project) ?? ""
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? project
        remote = try c.decodeIfPresent(Bool.self, forKey: .remote) ?? false
        branch = try c.decodeIfPresent(String.self, forKey: .branch) ?? ""
        head = try c.decodeIfPresent(String.self, forKey: .head)
        base = try c.decodeIfPresent(String.self, forKey: .base)
        unstaged = try c.decodeIfPresent(Int.self, forKey: .unstaged) ?? 0
        staged = try c.decodeIfPresent(Int.self, forKey: .staged) ?? 0
        branchChanges = try c.decodeIfPresent(Int.self, forKey: .branchChanges) ?? 0
        chips = try c.decodeIfPresent([ReviewChip].self, forKey: .chips) ?? []
    }
}

struct ReviewChange: Decodable, Hashable, Identifiable {
    let path: String
    let status: String
    let added: Int?
    let deleted: Int?

    var id: String { path + ":" + status }

    init(path: String, status: String, added: Int? = nil, deleted: Int? = nil) {
        self.path = path
        self.status = status
        self.added = added
        self.deleted = deleted
    }

    var statusLetter: String {
        let trimmed = status.trimmingCharacters(in: .whitespaces)
        if status == "??" { return "U" }
        if trimmed.isEmpty { return "?" }
        return String(trimmed.prefix(1))
    }

    var isConflict: Bool {
        ["DD", "AU", "UD", "UA", "DU", "AA", "UU"].contains(status)
    }
}

struct ReviewTreeEntry: Decodable, Hashable, Identifiable {
    let name: String
    let path: String
    let directory: Bool
    let bytes: UInt64?

    var id: String { path }
}

struct ReviewPreview: Decodable, Equatable {
    let path: String
    let text: String
    let binary: Bool
    let truncated: Bool
    let bytes: UInt64
    let base64: String?
    let mediaType: String?
    /// Full commit hash the file was read at; nil for the current file and
    /// from computers that cannot read a file at a commit.
    let rev: String?

    private enum CodingKeys: String, CodingKey {
        case path, text, binary, truncated, bytes, base64, rev
        case mediaType = "media_type"
    }

    init(
        path: String, text: String, binary: Bool, truncated: Bool, bytes: UInt64,
        base64: String? = nil, mediaType: String? = nil, rev: String? = nil
    ) {
        self.path = path
        self.text = text
        self.binary = binary
        self.truncated = truncated
        self.bytes = bytes
        self.base64 = base64
        self.mediaType = mediaType
        self.rev = rev
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decodeIfPresent(String.self, forKey: .path) ?? ""
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        binary = try c.decodeIfPresent(Bool.self, forKey: .binary) ?? false
        truncated = try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
        bytes = try c.decodeIfPresent(UInt64.self, forKey: .bytes) ?? 0
        base64 = try c.decodeIfPresent(String.self, forKey: .base64)
        mediaType = try c.decodeIfPresent(String.self, forKey: .mediaType)
        rev = try c.decodeIfPresent(String.self, forKey: .rev)
    }
}

/// A preview asked for at one commit. `atCommit` is false when the computer
/// could not read the file at that commit and sent the current file instead.
struct ReviewPreviewAt: Equatable {
    let preview: ReviewPreview
    let atCommit: Bool
}

/// Reading a review file at one commit (`review_preview.rev`).
enum ReviewRev {
    /// A full lowercase commit hash: 40 (SHA-1) or 64 (SHA-256) hex digits.
    static func isFullHash(_ text: String) -> Bool {
        (text.utf8.count == 40 || text.utf8.count == 64)
            && text.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }

    /// True when a computer answered a preview with this file at `rev`.
    static func isAtCommit(_ preview: ReviewPreview, rev: String) -> Bool {
        preview.rev == rev
    }

    /// An older computer refuses a preview at a commit with one of these;
    /// the app then shows the current file and says so.
    static func shouldFallBack(_ error: Error) -> Bool {
        switch error {
        case let RPCError.refused(code), let RPCError.refusedMessage(code, _):
            return code == "invalid" || code == "unsupported"
        default:
            return false
        }
    }

    /// Short hash for titles: the commit's own short hash or 8 digits.
    static func short(_ hash: String, known: String?) -> String {
        if let known, !known.isEmpty { return known }
        return String(hash.prefix(8))
    }
}

struct ReviewHistoryEntry: Decodable, Hashable, Identifiable {
    let hash: String
    let short: String
    let author: String
    let date: String
    let subject: String

    var id: String { hash }
}

struct ReviewBlameLine: Decodable, Hashable, Identifiable {
    let line: Int
    let hash: String
    let short: String
    let author: String
    let date: String
    let summary: String
    let text: String
    let uncommitted: Bool

    var id: Int { line }
}

struct ReviewCommit: Decodable, Equatable {
    let hash: String
    let short: String
    let author: String
    let email: String
    let date: String
    let subject: String
    let message: String
    let files: [ReviewChange]
    let unified: String
    let truncated: Bool
    let chips: [ReviewChip]
}

struct ReviewDiff: Equatable {
    let path: String
    let scope: ReviewScope
    let unified: String
    let truncated: Bool
    let binary: Bool
    let added: Int
    let deleted: Int
}

struct ReviewSearchResult: Equatable {
    let query: String
    let paths: [String]
    let truncated: Bool
}

/// One review response, tagged by `kind`.
enum ReviewPayload: Decodable, Equatable {
    case summary(ReviewSummary)
    case changes(scope: ReviewScope, changes: [ReviewChange], truncated: Bool)
    case diff(ReviewDiff)
    case tree(path: String, entries: [ReviewTreeEntry], truncated: Bool)
    case search(ReviewSearchResult)
    case preview(ReviewPreview)
    case history(path: String, commits: [ReviewHistoryEntry], truncated: Bool)
    case blame(path: String, lines: [ReviewBlameLine], truncated: Bool)
    case commit(ReviewCommit)

    private enum Keys: String, CodingKey {
        case kind, summary, scope, changes, truncated, path, unified, binary, added, deleted
        case entries, query, paths, preview, commits, lines, commit
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "summary":
            self = .summary(try c.decode(ReviewSummary.self, forKey: .summary))
        case "changes":
            self = .changes(
                scope: try c.decode(ReviewScope.self, forKey: .scope),
                changes: try c.decode([ReviewChange].self, forKey: .changes),
                truncated: try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
            )
        case "diff":
            self = .diff(ReviewDiff(
                path: try c.decode(String.self, forKey: .path),
                scope: try c.decode(ReviewScope.self, forKey: .scope),
                unified: try c.decodeIfPresent(String.self, forKey: .unified) ?? "",
                truncated: try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false,
                binary: try c.decodeIfPresent(Bool.self, forKey: .binary) ?? false,
                added: try c.decodeIfPresent(Int.self, forKey: .added) ?? 0,
                deleted: try c.decodeIfPresent(Int.self, forKey: .deleted) ?? 0
            ))
        case "tree":
            self = .tree(
                path: try c.decodeIfPresent(String.self, forKey: .path) ?? "",
                entries: try c.decode([ReviewTreeEntry].self, forKey: .entries),
                truncated: try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
            )
        case "search":
            self = .search(ReviewSearchResult(
                query: try c.decodeIfPresent(String.self, forKey: .query) ?? "",
                paths: try c.decode([String].self, forKey: .paths),
                truncated: try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
            ))
        case "preview":
            self = .preview(try c.decode(ReviewPreview.self, forKey: .preview))
        case "history":
            self = .history(
                path: try c.decodeIfPresent(String.self, forKey: .path) ?? "",
                commits: try c.decode([ReviewHistoryEntry].self, forKey: .commits),
                truncated: try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
            )
        case "blame":
            self = .blame(
                path: try c.decodeIfPresent(String.self, forKey: .path) ?? "",
                lines: try c.decode([ReviewBlameLine].self, forKey: .lines),
                truncated: try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
            )
        case "commit":
            self = .commit(try c.decode(ReviewCommit.self, forKey: .commit))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind, in: c, debugDescription: "Unknown review payload kind \(kind)"
            )
        }
    }
}

/// Plain text for review error codes.
enum ReviewErrorText {
    static func text(_ code: String) -> String? {
        switch code {
        case "unsupported": return "Review is not available for this project yet."
        case "not_found": return "The project is gone."
        case "forbidden": return "The computer does not allow review. Turn on terminal access and View access."
        default: return nil
        }
    }
}
