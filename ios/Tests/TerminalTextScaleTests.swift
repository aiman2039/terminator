import Foundation
import Testing
@testable import TerminatorRemote

struct TerminalTextScaleTests {
    @Test func presetsSnapAndPersist() {
        let suite = "TerminalTextScaleTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        #expect(TerminalTextScale.load(defaults: defaults) == 1)
        #expect(TerminalTextScale.presets.min() == 0.85)
        #expect(TerminalTextScale.snapped(1.2) == 1.15)
        #expect(TerminalTextScale.snapped(0.5) == 0.85)
        #expect(TerminalTextScale.snapped(1.27) == 1.3)
        TerminalTextScale.save(1.5, defaults: defaults)
        #expect(TerminalTextScale.load(defaults: defaults) == 1.5)
        #expect(TerminalTextScale.label(1.15) == "115%")
    }
}
