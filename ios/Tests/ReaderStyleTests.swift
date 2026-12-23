import Foundation
import Testing
@testable import TerminatorRemote

struct ReaderStyleTests {
    @Test func defaultsSuitTerminalOutput() {
        #expect(ReaderStyle.defaults.wrap == false)
        #expect(ReaderStyle.defaults.face == .mono)
    }

    @Test func clampsAndSnapsSizes() {
        #expect(ReaderStyle.clampSize(3) == ReaderStyle.sizeRange.lowerBound)
        #expect(ReaderStyle.clampSize(99) == ReaderStyle.sizeRange.upperBound)
        #expect(ReaderStyle.clampSize(13.4) == 13)
        #expect(ReaderStyle.clampSize(.nan) == ReaderStyle.sizeRange.lowerBound)
        var style = ReaderStyle.defaults
        style.lineSpacing = -4
        #expect(style.clamped().lineSpacing == 0)
    }

    @Test func savesAndKeepsTheEarlierTerminalStyle() {
        let suite = "ReaderStyleTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        #expect(ReaderStyle.load(defaults: defaults) == .defaults)
        var style = ReaderStyle.defaults
        style.fontSize = 40
        style.palette = .sepia
        style.wrap = true
        style.save(defaults: defaults)
        let loaded = ReaderStyle.load(defaults: defaults)
        #expect(loaded.fontSize == ReaderStyle.sizeRange.upperBound)
        #expect(loaded.palette == .sepia)
        #expect(loaded.wrap)
        // Styles saved before chat lost its Reader are still read.
        #expect(defaults.data(forKey: "reader-style.terminal") != nil)
    }
}
