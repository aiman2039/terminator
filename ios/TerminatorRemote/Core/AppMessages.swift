import Foundation

/// One Agents inbox notice as the daemon sends it in `notices` / `list`.
struct Notice: Decodable, Identifiable, Hashable {
    let id: String
    let agent: String
    let project: String
    let state: String
    let createdMs: Int64?
    /// Only present when notice text is opted in on the computer.
    let text: String?

    var created: Date? {
        createdMs.map { Date(timeIntervalSince1970: TimeInterval($0) / 1000) }
    }

    init(id: String, agent: String, project: String, state: String, createdMs: Int64?, text: String?) {
        self.id = id
        self.agent = agent
        self.project = project
        self.state = state
        self.createdMs = createdMs
        self.text = text
    }

    private enum Keys: String, CodingKey {
        case id, agent, project, state, text
        case createdMs = "created_ms"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        if let number = try? c.decode(Int64.self, forKey: .id) {
            id = String(number)
        } else {
            id = try c.decode(String.self, forKey: .id)
        }
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? "agent"
        project = try c.decodeIfPresent(String.self, forKey: .project) ?? ""
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? ""
        // The daemon sends 0 when it has no time.
        createdMs = try c.decodeIfPresent(Int64.self, forKey: .createdMs).flatMap { $0 > 0 ? $0 : nil }
        text = try c.decodeIfPresent(String.self, forKey: .text).flatMap { $0.isEmpty ? nil : $0 }
    }
}

/// Phone → daemon application requests (allowlist; nothing else is ever sent).
enum AppRequest: Equatable {
    case list
    case peek(notice: String)
    case reply(notice: String, state: String, text: String)
    case dismiss(notice: String)
    case snooze(notice: String, minutes: Int)
    /// Hex APNs token. An empty token asks the daemon to stop pushing to this device.
    case apns(token: String)

    func json(id: Int) throws -> Data {
        var object: [String: Any] = ["id": id]
        switch self {
        case .list:
            object["op"] = "list"
        case let .peek(notice):
            object["op"] = "peek"
            object["notice"] = notice
        case let .reply(notice, state, text):
            object["op"] = "reply"
            object["notice"] = notice
            object["state"] = state
            object["text"] = ReplyText.sanitize(text)
        case let .dismiss(notice):
            object["op"] = "dismiss"
            object["notice"] = notice
        case let .snooze(notice, minutes):
            object["op"] = "snooze"
            object["notice"] = notice
            object["minutes"] = minutes
        case let .apns(token):
            object["op"] = "apns"
            object["token"] = token
        }
        return try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
    }
}

/// Daemon → phone: a response (`id` set) or an unsolicited message (`op` set).
struct IncomingMessage: Decodable, Equatable {
    let id: Int?
    let ok: Bool?
    let error: String?
    let op: String?
    let items: [Notice]?
    let screen: String?
    /// `paired` message: the push key (base64url, 32 bytes).
    let pushKey: String?

    private enum CodingKeys: String, CodingKey {
        case id, ok, error, op, items, screen
        case pushKey = "push_key"
    }

    static func decode(_ data: Data) throws -> IncomingMessage {
        try JSONDecoder().decode(IncomingMessage.self, from: data)
    }
}

/// Plain text for a daemon error code.
enum RemoteErrorText {
    static func text(_ code: String) -> String {
        switch code {
        case "stale": return "The notice changed on the computer. Nothing was typed."
        case "not_found": return "The notice is gone."
        case "timeout": return "The computer did not answer."
        default: return "The computer refused: \(code)."
        }
    }
}
