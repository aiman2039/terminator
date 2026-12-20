import Foundation

/// Read-only project review of one computer (`remote-review-v1`).
extension HostClient {
    /// The computer serves read-only review (terminal switch on) and managed
    /// policy allows terminal access.
    var reviewCapability: Bool {
        capabilities.contains(ReviewCapability.review) && ManagedPolicy.load().allowsTerminal
    }

    /// Review needs View or Full control for this iPhone.
    var canReview: Bool {
        reviewCapability && hostsInfo?.canView == true
    }

    private func ensureReviewAllowed() throws {
        guard ManagedPolicy.load().allowsTerminal else {
            throw PolicyError.refused("Terminal access is disabled by your organization.")
        }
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
        let (auth, ctr) = try await reviewAuth(project: project)
        guard case let .diff(diff) = try await reviewCall(
            .reviewDiff(project: project, path: path, scope: scope, auth: auth, openCtr: ctr)
        ) else {
            throw RPCError.refused("invalid")
        }
        return diff
    }

    func reviewTree(project: String, path: String) async throws -> (entries: [ReviewTreeEntry], truncated: Bool) {
        let (auth, ctr) = try await reviewAuth(project: project)
        guard case let .tree(_, entries, truncated) = try await reviewCall(
            .reviewTree(project: project, path: path, auth: auth, openCtr: ctr)
        ) else {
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
        let (auth, ctr) = try await reviewAuth(project: project)
        guard case let .preview(preview) = try await reviewCall(
            .reviewPreview(project: project, path: path, auth: auth, openCtr: ctr)
        ) else {
            throw RPCError.refused("invalid")
        }
        return preview
    }

    /// Reads `path` as it was at the full commit hash `rev`. An older
    /// computer refuses `rev` or ignores it; then the current file comes back
    /// with `atCommit` false so the screen can say so.
    func reviewPreview(project: String, path: String, rev: String) async throws -> ReviewPreviewAt {
        guard ReviewRev.isFullHash(rev) else {
            return ReviewPreviewAt(preview: try await reviewPreview(project: project, path: path), atCommit: false)
        }
        do {
            let (auth, ctr) = try await reviewAuth(project: project)
            guard case let .preview(preview) = try await reviewCall(
                .reviewPreview(project: project, path: path, rev: rev, auth: auth, openCtr: ctr)
            ) else {
                throw RPCError.refused("invalid")
            }
            return ReviewPreviewAt(preview: preview, atCommit: ReviewRev.isAtCommit(preview, rev: rev))
        } catch {
            guard ReviewRev.shouldFallBack(error), !Task.isCancelled else { throw error }
            return ReviewPreviewAt(preview: try await reviewPreview(project: project, path: path), atCommit: false)
        }
    }

    func reviewHistory(
        project: String, path: String
    ) async throws -> (commits: [ReviewHistoryEntry], truncated: Bool) {
        let (auth, ctr) = try await reviewAuth(project: project)
        guard case let .history(_, commits, truncated) = try await reviewCall(
            .reviewHistory(project: project, path: path, auth: auth, openCtr: ctr)
        ) else {
            throw RPCError.refused("invalid")
        }
        return (commits, truncated)
    }

    func reviewBlame(project: String, path: String) async throws -> (lines: [ReviewBlameLine], truncated: Bool) {
        let (auth, ctr) = try await reviewAuth(project: project)
        guard case let .blame(_, lines, truncated) = try await reviewCall(
            .reviewBlame(project: project, path: path, auth: auth, openCtr: ctr)
        ) else {
            throw RPCError.refused("invalid")
        }
        return (lines, truncated)
    }

    func reviewCommit(project: String, hash: String) async throws -> ReviewCommit {
        let (auth, ctr) = try await reviewAuth(project: project)
        guard case let .commit(commit) = try await reviewCall(
            .reviewCommit(project: project, hash: hash, auth: auth, openCtr: ctr)
        ) else {
            throw RPCError.refused("invalid")
        }
        return commit
    }

    /// One Face ID approval per review session, then signatures over this
    /// Noise session for each read with a growing counter. The approval locks
    /// when the app leaves the foreground or after the idle timeout.
    private func reviewAuth(project: String) async throws -> (String, UInt64) {
        try ensureReviewAllowed()
        let key = try await unlock.key(blob: pairing.keyBlob, reason: "Review files on \(name)")
        guard rpc != nil, let hash = handshakeHash else { throw RPCError.closed }
        let ctr = openCounter.next()
        let message = OpenAuthMessage.bytes(
            roomId: pairing.roomId,
            handshakeHash: hash,
            kind: "review",
            session: project,
            mode: "view",
            openCtr: ctr
        )
        return (Base64URL.encode(try key.sign(message)), ctr)
    }

    private func reviewCall(_ request: AppRequest) async throws -> ReviewPayload {
        try ensureReviewAllowed()
        let reply = try await call(request)
        guard let review = reply.review else { throw RPCError.refused("invalid") }
        return review
    }
}
