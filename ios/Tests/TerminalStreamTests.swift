import Foundation
import Testing
@testable import TerminatorRemote

private func opened(mode: String = "view", owner: String = "desktop") -> Opened {
    Opened(stream: 7, resume: "r", mode: mode, rows: 24, cols: 80, sizeOwner: owner, agent: nil)
}

private func frame(_ off: UInt64, _ text: String, flags: UInt8 = 0, stream: UInt32 = 7) -> TermOutputFrame {
    TermOutputFrame(stream: stream, off: off, flags: flags, bytes: Data(text.utf8))
}

struct TerminalStreamTests {
    let start = Date(timeIntervalSince1970: 1000)

    @Test func outputWaitsForTheSnapshotThenFeedsInOrder() {
        var stream = TerminalStream(opened: opened())
        #expect(stream.receive(frame(0, "early"), now: start).isEmpty)
        let snap = stream.receive(frame(5, "abc", flags: TermOutputFrame.snapshotStart), now: start)
        #expect(snap == [.reset, .feed(Data("abc".utf8))])
        #expect(stream.receive(frame(8, "de"), now: start) == [.feed(Data("de".utf8))])
        #expect(stream.resumeOffset == 10)
    }

    @Test func replayAfterResumeDropsTheOverlapAndAGapAsksForResync() {
        var stream = TerminalStream(opened: opened())
        _ = stream.receive(frame(0, "hello", flags: TermOutputFrame.snapshotStart), now: start)
        #expect(stream.receive(frame(3, "lo!"), now: start) == [.feed(Data("!".utf8))])
        #expect(stream.receive(frame(2, "ll"), now: start).isEmpty)
        #expect(stream.receive(frame(99, "x"), now: start) == [.resync])
        #expect(stream.receive(frame(100, "y"), now: start).isEmpty, "waits for the resync snapshot")
    }

    @Test func acksEvery64KiBOr250Milliseconds() {
        var stream = TerminalStream(opened: opened())
        let big = String(repeating: "x", count: 64 * 1024)
        let actions = stream.receive(frame(0, big, flags: TermOutputFrame.snapshotStart), now: start)
        #expect(actions.last == .ack(64 * 1024))
        _ = stream.receive(frame(64 * 1024, "a"), now: start)
        #expect(stream.ackIfDue(now: start.addingTimeInterval(0.1)) == nil)
        #expect(stream.ackIfDue(now: start.addingTimeInterval(0.3)) == 64 * 1024 + 1)
        #expect(stream.ackIfDue(now: start.addingTimeInterval(1)) == nil)
    }

    @Test func pausedStreamIgnoresOutputAndUnpauseWaitsForSnapshot() {
        var stream = TerminalStream(opened: opened())
        _ = stream.receive(frame(0, "a", flags: TermOutputFrame.snapshotStart), now: start)
        #expect(!stream.needsSnapshotAfterResume)
        stream.pause()
        #expect(!stream.needsSnapshotAfterResume)
        #expect(stream.receive(frame(1, "b"), now: start).isEmpty)
        stream.unpause()
        #expect(stream.needsSnapshotAfterResume)
        #expect(stream.receive(frame(2, "c"), now: start).isEmpty)
        #expect(stream.receive(frame(2, "s", flags: TermOutputFrame.snapshotStart | TermOutputFrame.resync), now: start).first == .reset)
        #expect(!stream.needsSnapshotAfterResume)
    }

    @Test func otherStreamsAndEndedStreamsAreIgnored() {
        var stream = TerminalStream(opened: opened())
        #expect(stream.receive(frame(0, "x", flags: TermOutputFrame.snapshotStart, stream: 8), now: start).isEmpty)
        stream.end("exited")
        #expect(stream.receive(frame(0, "x", flags: TermOutputFrame.snapshotStart), now: start).isEmpty)
        #expect(!stream.controls)
    }

    @Test func phoneResizesOnlyInControlWithoutADesktop() {
        #expect(!TerminalStream(opened: opened(mode: "view", owner: "none")).canResize)
        #expect(!TerminalStream(opened: opened(mode: "control", owner: "desktop")).canResize)
        var stream = TerminalStream(opened: opened(mode: "control", owner: "none"))
        #expect(stream.canResize)
        stream.size(rows: 30, cols: 100, owner: "desktop")
        #expect(!stream.canResize)
    }

    @Test func resumeAnswerAppliesModeAndSize() {
        var stream = TerminalStream(opened: opened(mode: "view", owner: "desktop"))
        stream.applyResumed(
            Opened(stream: 7, resume: "r", mode: "control", rows: 40, cols: 100, sizeOwner: "phone", agent: nil)
        )
        #expect(stream.mode == "control")
        #expect(stream.rows == 40 && stream.cols == 100)
        #expect(stream.sizeOwner == "phone")
        #expect(stream.canResize)
    }

    @Test func resumeWithoutASizeKeepsTheShownGrid() {
        var stream = TerminalStream(opened: opened(mode: "control", owner: "phone"))
        stream.applyResumed(
            Opened(stream: 7, resume: "r", mode: "control", rows: 0, cols: 0, sizeOwner: nil, agent: nil)
        )
        #expect(stream.rows == 24 && stream.cols == 80)
        #expect(stream.mode == "control")
    }

    @Test func reflowStreamReclaimsItsSizeAfterResume() {
        var stream = TerminalStream(opened: opened(mode: "control", owner: "phone"))
        #expect(stream.reclaimsSizeAfterResume(reflow: true, hasPhoneSize: true))
        #expect(!stream.reclaimsSizeAfterResume(reflow: false, hasPhoneSize: true))
        #expect(!stream.reclaimsSizeAfterResume(reflow: true, hasPhoneSize: false))
        stream.pause()
        #expect(!stream.reclaimsSizeAfterResume(reflow: true, hasPhoneSize: true))
        let view = TerminalStream(opened: opened(mode: "view"))
        #expect(!view.reclaimsSizeAfterResume(reflow: true, hasPhoneSize: true))
    }

    @Test func keysAreCoalescedWithGrowingSeq() throws {
        var keys = KeyBuffer()
        keys.add(Data("l".utf8), now: start)
        keys.add(Data("s".utf8), now: start.addingTimeInterval(0.01))
        #expect(keys.take(stream: 7, now: start.addingTimeInterval(0.02)).isEmpty)
        let frames = keys.take(stream: 7, now: start.addingTimeInterval(0.04))
        #expect(frames == [try TermInputFrame.encode(stream: 7, seq: 1, bytes: Data("ls".utf8))])
        keys.add(Data(repeating: 0x61, count: 5000), now: start)
        let split = keys.take(stream: 7, now: start, force: true)
        #expect(split.count == 2)
        #expect(split.first?[5..<9] == Data([0, 0, 0, 2]))
    }

    @Test func barKeysAndCtrlMakeTheUsualBytes() {
        #expect(BarKey.escape.bytes() == Data([0x1b]))
        #expect(BarKey.up.bytes() == Data("\u{1b}[A".utf8))
        #expect(BarKey.up.bytes(applicationCursor: true) == Data("\u{1b}OA".utf8))
        #expect(BarKey.interrupt.bytes() == Data([3]))
        #expect(BarKey.control.bytes() == nil)
        #expect(BarKey.shiftTab.bytes() == Data("\u{1b}[Z".utf8))
        #expect(BarKey.up.bytes(applicationCursor: true, control: true) == Data("\u{1b}[1;5A".utf8))
        #expect(BarKey.pageUp.bytes() == Data("\u{1b}[5~".utf8))
        #expect(BarKey.reverseSearch.bytes() == Data([0x12]))
        #expect(BarKey.endOfInput.bytes() == Data([0x04]))
        #expect(BarKey.tab.usesControl == false)
        #expect(BarKey.left.usesControl)
        #expect(BarKey.slash.bytes(control: true) == Data([0x1F]))
        #expect(ControlKey.apply(Data("c".utf8)) == Data([3]))
        #expect(ControlKey.apply(Data("C".utf8)) == Data([3]))
        #expect(ControlKey.apply(Data("ab".utf8)) == Data("ab".utf8))
    }

    @Test func plaintextKindsAndInputLimits() {
        #expect(PlainKind.of(Data("{}".utf8)) == .json)
        #expect(PlainKind.of(Data([1, 0])) == .output)
        #expect(PlainKind.of(Data([2])) == .input)
        #expect(PlainKind.of(Data()) == .unknown)
        #expect(throws: TermWireError.empty) { try TermInputFrame.encode(stream: 1, seq: 1, bytes: Data()) }
        #expect(throws: TermWireError.tooLarge) { try TermInputFrame.encode(stream: 1, seq: 1, bytes: Data(count: 4097)) }
        #expect(throws: TermWireError.short) { try TermOutputFrame.decode(Data([1, 0, 0])) }
    }

    @Test func openCounterOnlyGrows() {
        var counter = OpenCounter()
        #expect(counter.next() == 1)
        #expect(counter.next() == 2)
    }
}
