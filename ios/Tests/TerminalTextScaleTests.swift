import Foundation
import Testing
@testable import TerminatorRemote

struct TerminalTextScaleTests {
    @Test func presetsSnapAndPersist() {
        let suite = "TerminalTextScaleTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        #expect(TerminalTextScale.load(defaults: defaults) == 1)
        #expect(TerminalTextScale.presets.contains(0.5))
        #expect(TerminalTextScale.snapped(1.2) == 1.25)
        #expect(TerminalTextScale.snapped(0.8) == 0.75)
        #expect(TerminalTextScale.snapped(0.52) == 0.5)
        TerminalTextScale.save(1.5, defaults: defaults)
        #expect(TerminalTextScale.load(defaults: defaults) == 1.5)
        #expect(TerminalTextScale.label(1.25) == "125%")
    }
}
