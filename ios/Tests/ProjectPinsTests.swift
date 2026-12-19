import Foundation
import Testing
@testable import TerminatorRemote

struct ProjectPinsTests {
    @Test func pinsAreRememberedPerComputer() {
        let suite = "ProjectPinsTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let a = ProjectPins(host: "roomA", defaults: defaults)
        let b = ProjectPins(host: "roomB", defaults: defaults)
        #expect(a.all().isEmpty)
        #expect(a.toggle("p1") == ["p1"])
        #expect(a.toggle("p2") == ["p1", "p2"])
        #expect(b.all().isEmpty)
        #expect(a.toggle("p1") == ["p2"])
        #expect(ProjectPins(host: "roomA", defaults: defaults).all() == ["p2"])
        a.clear()
        #expect(a.all().isEmpty)
        #expect(b.toggle("p1") == ["p1"])
    }
}
