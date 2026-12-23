import Foundation
import LocalAuthentication

/// Allow once or Deny for one permission prompt.
enum PermissionChoice: Equatable {
    case allowOnce
    case deny

    func request(for notice: Notice, auth: String) -> AppRequest? {
        guard let prompt = notice.permission else { return nil }
        switch self {
        case .allowOnce:
            guard !prompt.truncated else { return nil }
            return .allow(notice: notice.id, eventSeq: prompt.eventSeq, auth: auth)
        case .deny:
            return .deny(notice: notice.id, eventSeq: prompt.eventSeq, auth: auth)
        }
    }

    /// The toast after the computer sent the key.
    var doneText: String {
        switch self {
        case .allowOnce: return "Allowed once."
        case .deny: return "Denied."
        }
    }
}

/// What the permission screen shows after an answer.
enum PermissionOutcome: Equatable {
    case done(String)
    /// The prompt closed or changed on the computer; nothing was sent.
    case closed
    case failed(String)

    static let closedText = "This request is closed. Nothing was sent."

    static func from(error: Error) -> PermissionOutcome {
        if let code = (error as? RPCError)?.code, code == "stale" || code == "not_found" {
            return .closed
        }
        return .failed(RemoteError.describe(error))
    }
}

/// The permission screen is offered only when the computer can answer it.
enum PermissionGate {
    static func offers(_ notice: Notice, capabilities: Set<String>) -> Bool {
        capabilities.contains(Capability.permissionReply)
            && notice.state == "waiting_permission"
            && notice.permission != nil
    }

    /// The computer can send the full request of this prompt.
    static func offersDetails(_ notice: Notice, capabilities: Set<String>) -> Bool {
        offers(notice, capabilities: capabilities)
            && capabilities.contains(Capability.permissionDetails)
            && notice.permission?.details == true
    }
}

enum PermissionAuthError: Error {
    case cancelled
}

/// Face ID reason for each answer: a fresh key context every time, never the
/// connect approval.
enum PermissionAuth {
    static func reason(_ choice: PermissionChoice) -> String {
        choice == .allowOnce ? "Allow this request once" : "Deny this request"
    }
}
