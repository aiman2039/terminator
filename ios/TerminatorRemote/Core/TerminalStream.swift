import Foundation

/// What the terminal view does with one output frame.
enum TerminalAction: Equatable {
    /// Clear the terminal before the bytes that follow (snapshot or resync).
    case reset
    case feed(Data)
    /// Send `term_ack` with this offset.
    case ack(UInt64)
    /// A gap in the offsets: pause and unpause to get a resync snapshot.
    case resync
}

/// The phone side of one terminal stream: offsets, acks, snapshots, pause.
/// Pure state; the caller does the IO.
struct TerminalStream: Equatable {
    static let ackBytes: UInt64 = 64 * 1024
    static let ackDelay: TimeInterval = 0.25

    let stream: UInt32
    let resume: String
    var mode: String
    var rows: Int
    var cols: Int
    /// `desktop`, `phone` or `none`.
    var sizeOwner: String
    /// The next offset this phone expects.
    private(set) var nextOff: UInt64 = 0
    private(set) var acked: UInt64 = 0
    /// When the first byte after the last ack came.
    private(set) var unackedSince: Date?
    private(set) var paused = false
    /// True until the first snapshot start arrives.
    private(set) var waitingSnapshot = true
    private(set) var ended: String?

    init(opened: Opened) {
        stream = opened.stream
        resume = opened.resume
        mode = opened.mode ?? "view"
        rows = opened.rows ?? 24
        cols = opened.cols ?? 80
        sizeOwner = opened.sizeOwner ?? "none"
    }

    var controls: Bool { mode == "control" && ended == nil }
    /// The phone may send `term_resize` (no desktop holds the size).
    var canResize: Bool { controls && sizeOwner != "desktop" }

    /// Applies one frame at `now`.
    mutating func receive(_ frame: TermOutputFrame, now: Date) -> [TerminalAction] {
        guard frame.stream == stream, ended == nil, !paused else { return [] }
        var actions: [TerminalAction] = []
        var bytes = frame.bytes
        if frame.flags & TermOutputFrame.snapshotStart != 0 {
            actions.append(.reset)
            waitingSnapshot = false
            nextOff = frame.off
        } else if waitingSnapshot {
            return []
        } else if frame.off > nextOff {
            waitingSnapshot = true
            return [.resync]
        } else if frame.off < nextOff {
            // A replay after resume: drop what the terminal already has.
            let overlap = Int(min(nextOff - frame.off, UInt64(bytes.count)))
            bytes = bytes.dropFirst(overlap)
            if bytes.isEmpty { return [] }
        }
        nextOff = max(nextOff, frame.off + UInt64(frame.bytes.count))
        if !bytes.isEmpty { actions.append(.feed(Data(bytes))) }
        if unackedSince == nil { unackedSince = now }
        if let off = ackIfDue(now: now) { actions.append(.ack(off)) }
        return actions
    }

    /// The offset to acknowledge now, if the policy says so (64 KiB or 250 ms).
    mutating func ackIfDue(now: Date) -> UInt64? {
        guard nextOff > acked, let since = unackedSince else { return nil }
        guard nextOff - acked >= Self.ackBytes || now.timeIntervalSince(since) >= Self.ackDelay else { return nil }
        acked = nextOff
        unackedSince = nil
        return nextOff
    }

    /// A hidden screen: the daemon sends nothing until `unpause`.
    mutating func pause() {
        paused = true
    }

    /// Unpause: the daemon sends a resync snapshot.
    mutating func unpause() {
        paused = false
        waitingSnapshot = true
    }

    /// After a reconnect: the offset for `resume`.
    var resumeOffset: UInt64 { nextOff }

    /// A visible stream that still waits for a snapshot after reconnect.
    var needsSnapshotAfterResume: Bool {
        !paused && waitingSnapshot && ended == nil
    }

    mutating func size(rows: Int, cols: Int, owner: String) {
        self.rows = rows
        self.cols = cols
        sizeOwner = owner
    }

    /// Applies the fields of a successful `resume` answer. A phone that left
    /// gave the size back to the desktop, so the answer may carry no size
    /// (0 × 0): keep the shown grid until `term_size` brings the real one.
    mutating func applyResumed(_ opened: Opened) {
        if let mode = opened.mode { self.mode = mode }
        if let rows = opened.rows, let cols = opened.cols, rows > 0, cols > 0 {
            self.rows = rows
            self.cols = cols
            if let owner = opened.sizeOwner { sizeOwner = owner }
        }
    }

    /// After a reconnect a phone-sized stream must claim its size again and
    /// get a fresh snapshot: while it was away the computer restored the
    /// desktop size, and the replayed output was drawn for that size.
    func reclaimsSizeAfterResume(reflow: Bool, hasPhoneSize: Bool) -> Bool {
        reflow && hasPhoneSize && controls && !paused
    }

    mutating func end(_ reason: String) {
        ended = reason
    }
}

/// Typed keys waiting for the 30 ms coalescing window, with the next `seq`.
struct KeyBuffer: Equatable {
    static let window: TimeInterval = 0.03

    private(set) var pending = Data()
    private(set) var seq: UInt32 = 0
    private(set) var since: Date?

    mutating func add(_ bytes: Data, now: Date) {
        if pending.isEmpty { since = now }
        pending.append(bytes)
    }

    /// The frames to send now: everything once the window passed (or `force`).
    mutating func take(stream: UInt32, now: Date, force: Bool = false) -> [Data] {
        guard let since, !pending.isEmpty else { return [] }
        guard force || now.timeIntervalSince(since) >= Self.window else { return [] }
        var frames: [Data] = []
        var rest = pending
        while !rest.isEmpty {
            let chunk = rest.prefix(TermInputFrame.maxBytes)
            rest = rest.dropFirst(chunk.count)
            seq &+= 1
            if let frame = try? TermInputFrame.encode(stream: stream, seq: seq, bytes: Data(chunk)) {
                frames.append(frame)
            }
        }
        pending = Data()
        self.since = nil
        return frames
    }
}
