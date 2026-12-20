import Foundation
import Testing
@testable import TerminatorRemote

struct ReaderStyleTests {
    @Test func defaultsDifferByKind() {
        let terminal = ReaderStyle.defaults(.terminal)
        let chat = ReaderStyle.defaults(.chat)
        #expect(terminal.wrap == false)
        #expect(terminal.face == .mono)
        #expect(chat.wrap == true)
        #expect(chat.face == .system)
    }

    @Test func clampsAndSnapsSizes() {
        #expect(ReaderStyle.clampSize(3) == ReaderStyle.sizeRange.lowerBound)
        #expect(ReaderStyle.clampSize(99) == ReaderStyle.sizeRange.upperBound)
        #expect(ReaderStyle.clampSize(13.4) == 13)
        #expect(ReaderStyle.clampSize(.nan) == ReaderStyle.sizeRange.lowerBound)
        var style = ReaderStyle.defaults(.terminal)
        style.lineSpacing = -4
        #expect(style.clamped().lineSpacing == 0)
    }

    @Test func savesPerKind() {
        let suite = "ReaderStyleTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        #expect(ReaderStyle.load(.terminal, defaults: defaults) == .defaults(.terminal))
        var style = ReaderStyle.defaults(.terminal)
        style.fontSize = 40
        style.palette = .sepia
        style.wrap = true
        style.save(.terminal, defaults: defaults)
        let loaded = ReaderStyle.load(.terminal, defaults: defaults)
        #expect(loaded.fontSize == ReaderStyle.sizeRange.upperBound)
        #expect(loaded.palette == .sepia)
        #expect(loaded.wrap)
        #expect(ReaderStyle.load(.chat, defaults: defaults) == .defaults(.chat))
    }
}
