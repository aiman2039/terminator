import CryptoKit
import Foundation

/// One input field of a permission prompt, exactly as the computer sent it.
struct PromptField: Decodable, Equatable {
    let name: String
    let value: String
}

/// The `permission_details` answer (`permission-details-v1`). It can hold
/// file content: only `PermissionReview` keeps it, while its screen shows.
struct PromptDetails: Decodable, Equatable {
    static let maxBytes = 8 * 1024
    static let maxFields = 32
    static let maxNameBytes = 64

    let tool: String
    let eventSeq: UInt64
    let fields: [PromptField]

    private enum CodingKeys: String, CodingKey {
        case tool, fields
        case eventSeq = "event_seq"
    }

    var bytes: Int {
        fields.reduce(tool.utf8.count) { $0 + $1.name.utf8.count + $1.value.utf8.count }
    }

    /// The screen can show everything: within the limits, not empty, and no
    /// hidden character (a line break and a tab are visible). The Rust core
    /// checks the same rules again before it signs.
    var isShowable: Bool {
        guard bytes <= Self.maxBytes, fields.count <= Self.maxFields,
              !tool.isEmpty, Self.isVisible(tool),
              let first = fields.first,
              first.value.unicodeScalars.contains(where: { !$0.properties.isWhitespace })
        else { return false }
        return fields.allSatisfy { field in
            !field.name.isEmpty && field.name.utf8.count <= Self.maxNameBytes
                && Self.isVisible(field.name) && Self.isVisible(field.value, breaks: true)
        }
    }

    private static func isVisible(_ text: String, breaks: Bool = false) -> Bool {
        text.unicodeScalars.allSatisfy { scalar in
            if breaks, scalar == "\n" || scalar == "\t" { return true }
            switch scalar.properties.generalCategory {
            case .control, .format, .lineSeparator, .paragraphSeparator: return false
            default: return true
            }
        }
    }
}

/// Never prints a value.
extension PromptField: CustomStringConvertible, CustomDebugStringConvertible {
    var description: String { "PromptField(\(name), \(value.utf8.count) bytes)" }
    var debugDescription: String { description }
}

extension PromptDetails: CustomStringConvertible, CustomDebugStringConvertible {
    var description: String { "PromptDetails(\(tool), \(fields.count) fields, \(bytes) bytes)" }
    var debugDescription: String { description }
}

/// What the screen showed when the user tapped Allow once; the core signs it.
struct ShownPrompt: Equatable {
    let notice: String
    let details: PromptDetails
}

/// `auth` and `details` of one `allow`.
struct PromptApproval: Equatable {
    let auth: String
    let details: String
}

/// The bytes behind an Allow with full details. The Rust core signs them; the
/// app uses the hash to check that the core signed what the screen showed.
enum PermissionDetailsMessage {
    /// `SHA256(ctx("permission-fields", "", part(tool) || part(name) || part(value) || …))`,
    /// `part(x)` = UTF-8 length as u32 BE, then the bytes.
    static func hash(_ details: PromptDetails) -> Data {
        var payload = Data()
        func part(_ text: String) {
            withUnsafeBytes(of: UInt32(text.utf8.count).bigEndian) { payload.append(contentsOf: $0) }
            payload.append(contentsOf: text.utf8)
        }
        part(details.tool)
        for field in details.fields {
            part(field.name)
            part(field.value)
        }
        return Data(SHA256.hash(data: RelayContext.bytes("permission-fields", roomId: "", payload)))
    }

    /// `ctx("permission-details", room_id, h || notice 0 || event_seq u64 BE || hash)`.
    static func bytes(roomId: String, handshakeHash: Data, shown: ShownPrompt) -> Data {
        var payload = handshakeHash
        payload.append(Data(shown.notice.utf8))
        payload.append(0)
        payload.append(shown.details.eventSeq.bigEndianBytes)
        payload.append(hash(shown.details))
        return RelayContext.bytes("permission-details", roomId: roomId, payload)
    }
}

/// One row of a field value on the screen. Each line of the value starts a
/// numbered row, so a soft wrap never looks like a line break. A very long
/// line continues in rows without a number: one huge text layer could draw
/// nothing.
struct PromptRow: Equatable {
    static let maxCharacters = 400

    /// The line number; nil on a continued line.
    let line: Int?
    let text: String

    static func rows(_ value: String) -> [PromptRow] {
        var rows: [PromptRow] = []
        for (index, line) in value.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            var rest = line
            var number: Int? = index + 1
            repeat {
                let part = rest.prefix(maxCharacters)
                rows.append(PromptRow(line: number, text: String(part)))
                rest = rest.dropFirst(part.count)
                number = nil
            } while !rest.isEmpty
        }
        return rows
    }
}

extension RPCError {
    /// After this error of an answer, the text on the screen is no longer
    /// known to be the open request, or its session ended.
    var endsReview: Bool {
        switch code {
        case "details", "stale", "not_found", "unsupported": return true
        case nil: return true
        default: return false
        }
    }
}

/// The full request on one permission screen, and when Allow once is on.
/// Memory only: the screen clears it when it closes or the app leaves.
@MainActor
final class PermissionReview: ObservableObject {
    enum Phase: Equatable {
        /// The computer offers no details: the summary rule decides.
        case summary
        /// Offered, not requested yet (or the connection dropped).
        case waiting
        case loading
        case shown
        /// No details now, with the reason. Only Deny is possible.
        case blocked(String)
    }

    @Published private(set) var phase = Phase.summary
    @Published private(set) var details: PromptDetails?
    @Published private(set) var reachedEnd = false
    /// Changes with every load and clear, so nothing late from an older text
    /// can fill the screen or turn Allow on.
    private(set) var generation = 0
    /// The computer that owns the session is older than the one that offered.
    private var unsupported = false

    /// Call when the live notice changes.
    func offer(_ offered: Bool) {
        if offered, !unsupported {
            if phase == .summary { phase = .waiting }
        } else if phase != .summary {
            reset(to: .summary)
        }
    }

    func canAllow(_ prompt: PermissionPrompt?) -> Bool {
        guard let prompt else { return false }
        switch phase {
        case .summary: return !prompt.truncated
        case .shown: return reachedEnd && details?.eventSeq == prompt.eventSeq
        case .waiting, .loading, .blocked: return false
        }
    }

    /// The end of the text of `generation` was on the screen.
    func endShown(_ generation: Int) {
        guard phase == .shown, generation == self.generation, !reachedEnd else { return }
        reachedEnd = true
    }

    /// Fetches the text once. Returns true when the request is closed.
    func load(eventSeq: UInt64, fetch: () async throws -> PromptDetails) async -> Bool {
        guard phase == .waiting else { return false }
        reset(to: .loading)
        let mine = generation
        do {
            let answer = try await fetch()
            guard mine == generation else { return false }
            guard answer.eventSeq == eventSeq else { throw RPCError.refused("stale") }
            guard answer.isShowable else { throw RPCError.refused("details") }
            details = answer
            phase = .shown
            return false
        } catch {
            guard mine == generation else { return false }
            return failed(error)
        }
    }

    /// Clears the text after an error of a load or an answer. Returns true
    /// when the request is closed.
    @discardableResult
    func failed(_ error: Error) -> Bool {
        switch (error as? RPCError)?.code {
        case "stale", "not_found":
            reset(to: .blocked(PermissionOutcome.closedText))
            return true
        case "unsupported":
            unsupported = true
            reset(to: .summary)
        case let code?:
            reset(to: .blocked(RemoteErrorText.text(code)))
        case nil:
            if let error = error as? RPCError, error == .closed || error == .timeout {
                // The next connection loads it again.
                reset(to: .waiting)
            } else {
                reset(to: .blocked(RemoteError.describe(error)))
            }
        }
        return false
    }

    /// Load again, after `blocked`.
    func retry() {
        if case .blocked = phase { reset(to: .waiting) }
    }

    /// The screen closed, the app went to the background, or the request ended.
    func clear() {
        reset(to: phase == .summary ? .summary : .waiting)
    }

    private func reset(to next: Phase) {
        generation += 1
        details = nil
        reachedEnd = false
        phase = next
    }
}
