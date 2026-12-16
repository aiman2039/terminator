import Foundation
import LocalAuthentication

/// Allow once or Deny for one permission prompt.
enum PermissionChoice: Equatable {
    case allowOnce
    case deny

    func request(for notice: Notice) -> AppRequest? {
        guard let prompt = notice.permission else { return nil }
        switch self {
        case .allowOnce: return .allow(notice: notice.id, eventSeq: prompt.eventSeq)
        case .deny: return .deny(notice: notice.id, eventSeq: prompt.eventSeq)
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
        if case let RPCError.refused(code) = error, code == "stale" || code == "not_found" {
            return .closed
        }
        return .failed(RemoteClient.describe(error))
    }
}

/// The permission screen is offered only when the computer can answer it.
enum PermissionGate {
    static func offers(_ notice: Notice, capabilities: Set<String>) -> Bool {
        capabilities.contains(Capability.permissionReply)
            && notice.state == "waiting_permission"
            && notice.permission != nil
    }
}

enum PermissionAuthError: Error {
    case cancelled
}

/// Face ID for each answer: a fresh context every time, never the connect approval.
enum PermissionAuth {
    static func confirm(_ choice: PermissionChoice) async throws {
        let context = LAContext()
        let reason = choice == .allowOnce ? "Allow this request once" : "Deny this request"
        do {
            try await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)
        } catch {
            throw PermissionAuthError.cancelled
        }
    }
}
