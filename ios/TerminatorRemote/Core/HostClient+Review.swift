import Foundation

/// Read-only project review of one computer (`remote-review-v1`).
extension HostClient {
    /// The computer serves read-only review (terminal switch on).
    var reviewCapability: Bool {
        capabilities.contains(ReviewCapability.review)
    }

    /// Review needs View or Full control for this iPhone.
    var canReview: Bool {
        reviewCapability && hostsInfo?.canView == true
    }

    func reviewSummary(project: String) async throws -> ReviewSummary {
        guard case let .summary(summary) = try await reviewCall(.reviewSummary(project: project)) else {
            throw RPCError.refused("invalid")
        }
        return summary
    }

    func reviewChanges(
        project: String, scope: ReviewScope
    ) async throws -> (changes: [ReviewChange], truncated: Bool) {
        guard case let .changes(_, changes, truncated) = try await reviewCall(
            .reviewChanges(project: project, scope: scope)
        ) else {
            throw RPCError.refused("invalid")
        }
        return (changes, truncated)
    }

    func reviewDiff(project: String, path: String, scope: ReviewScope) async throws -> ReviewDiff {
        guard case let .diff(diff) = try await reviewCall(.reviewDiff(project: project, path: path, scope: scope)) else {
            throw RPCError.refused("invalid")
        }
        return diff
    }

    func reviewTree(project: String, path: String) async throws -> (entries: [ReviewTreeEntry], truncated: Bool) {
        guard case let .tree(_, entries, truncated) = try await reviewCall(.reviewTree(project: project, path: path)) else {
            throw RPCError.refused("invalid")
        }
        return (entries, truncated)
    }

    func reviewSearch(project: String, query: String) async throws -> ReviewSearchResult {
        guard case let .search(result) = try await reviewCall(.reviewSearch(project: project, query: query)) else {
            throw RPCError.refused("invalid")
        }
        return result
    }

    func reviewPreview(project: String, path: String) async throws -> ReviewPreview {
        guard case let .preview(preview) = try await reviewCall(.reviewPreview(project: project, path: path)) else {
            throw RPCError.refused("invalid")
        }
        return preview
    }

    func reviewHistory(
        project: String, path: String
    ) async throws -> (commits: [ReviewHistoryEntry], truncated: Bool) {
        guard case let .history(_, commits, truncated) = try await reviewCall(
            .reviewHistory(project: project, path: path)
        ) else {
            throw RPCError.refused("invalid")
        }
        return (commits, truncated)
    }

    func reviewBlame(project: String, path: String) async throws -> (lines: [ReviewBlameLine], truncated: Bool) {
        guard case let .blame(_, lines, truncated) = try await reviewCall(.reviewBlame(project: project, path: path)) else {
            throw RPCError.refused("invalid")
        }
        return (lines, truncated)
    }

    func reviewCommit(project: String, hash: String) async throws -> ReviewCommit {
        guard case let .commit(commit) = try await reviewCall(.reviewCommit(project: project, hash: hash)) else {
            throw RPCError.refused("invalid")
        }
        return commit
    }

    private func reviewCall(_ request: AppRequest) async throws -> ReviewPayload {
        let reply = try await call(request)
        guard let review = reply.review else { throw RPCError.refused("invalid") }
        return review
    }
}
