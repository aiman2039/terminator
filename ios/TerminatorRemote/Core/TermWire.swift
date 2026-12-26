import Foundation

// Terminal and chat streams (`remote-terminal-v1`, docs/PHONE_RELAY.md and
// `crates/relay-proto/src/term`). A plaintext that starts with `{` is JSON,
// 0x01 is terminal output, 0x02 is typed keys. Numbers are big endian.

enum TermCapability {
    static let terminal = "remote-terminal-v1"
    static let reflow = "remote-terminal-reflow-v1"
    static let projectAdd = "remote-project-add-v1"
    static let chatSubmit = "remote-chat-submit-v1"
}

enum TermWireError: Error, Equatable {
    case short
    case tooLarge
    case empty
}

/// What one decrypted plaintext is.
enum PlainKind: Equatable {
    case json
    case output
    case input
    case unknown

    static func of(_ plaintext: Data) -> PlainKind {
        switch plaintext.first {
        case UInt8(ascii: "{"): return .json
        case 0x01: return .output
        case 0x02: return .input
        default: return .unknown
        }
    }
}

/// One 0x01 output frame: `0x01 || stream u32 || off u64 || flags u8 || bytes`.
struct TermOutputFrame: Equatable {
    static let snapshotStart: UInt8 = 1
    static let snapshotEnd: UInt8 = 2
    static let resync: UInt8 = 4
    static let maxBytes = 32 * 1024

    let stream: UInt32
    let off: UInt64
    let flags: UInt8
    let bytes: Data

    static func decode(_ data: Data) throws -> TermOutputFrame {
        let raw = [UInt8](data)
        guard raw.count >= 14, raw[0] == 0x01 else { throw TermWireError.short }
        let body = Data(raw[14...])
        guard body.count <= maxBytes else { throw TermWireError.tooLarge }
        return TermOutputFrame(
            stream: UInt32(bigEndianBytes: raw[1..<5]),
            off: UInt64(bigEndianBytes: raw[5..<13]),
            flags: raw[13],
            bytes: body
        )
    }

    /// The daemon side, kept here for tests.
    func encode() -> Data {
        var out = Data([0x01])
        out.append(stream.bigEndianBytes)
        out.append(off.bigEndianBytes)
        out.append(flags)
        out.append(bytes)
        return out
    }
}

/// One 0x02 typed-keys frame: `0x02 || stream u32 || seq u32 || bytes` (1 to 4096 bytes).
enum TermInputFrame {
    static let maxBytes = 4096

    static func encode(stream: UInt32, seq: UInt32, bytes: Data) throws -> Data {
        guard !bytes.isEmpty else { throw TermWireError.empty }
        guard bytes.count <= maxBytes else { throw TermWireError.tooLarge }
        var out = Data([0x02])
        out.append(stream.bigEndianBytes)
        out.append(seq.bigEndianBytes)
        out.append(bytes)
        return out
    }
}

/// The message a `term_open` / `chat_open` signs:
/// `ctx("term", room_id, h || kind 0 session 0 mode 0 || open_ctr u64 BE)`.
enum OpenAuthMessage {
    static func bytes(roomId: String, handshakeHash: Data, kind: String, session: String, mode: String, openCtr: UInt64) -> Data {
        var payload = handshakeHash
        for part in [kind, session, mode] {
            payload.append(Data(part.utf8))
            payload.append(0)
        }
        payload.append(openCtr.bigEndianBytes)
        return RelayContext.bytes("term", roomId: roomId, payload)
    }
}

/// The message an Allow or Deny signs:
/// `ctx("permission", room_id, h || notice 0 || event_seq u64 BE || allow)`.
enum PermissionAuthMessage {
    static func bytes(
        roomId: String,
        handshakeHash: Data,
        notice: String,
        eventSeq: UInt64,
        allow: Bool
    ) -> Data {
        var payload = handshakeHash
        payload.append(Data(notice.utf8))
        payload.append(0)
        payload.append(eventSeq.bigEndianBytes)
        payload.append(allow ? 1 : 0)
        return RelayContext.bytes("permission", roomId: roomId, payload)
    }
}

/// Open counters of one Noise session: each open uses a larger number.
struct OpenCounter: Equatable {
    private(set) var last: UInt64 = 0

    mutating func next() -> UInt64 {
        last += 1
        return last
    }
}

extension FixedWidthInteger {
    init<S: Sequence>(bigEndianBytes bytes: S) where S.Element == UInt8 {
        self = bytes.reduce(0) { ($0 << 8) | Self($1) }
    }

    var bigEndianBytes: Data {
        withUnsafeBytes(of: self.bigEndian) { Data($0) }
    }
}
