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

    @Test func sortingKeepsPinsFirstAndFallsBackToComputerOrder() {
        let projects = [
            ProjectInfo(id: "1", name: "beta"),
            ProjectInfo(id: "2", name: "Alpha"),
            ProjectInfo(id: "3", name: "gamma"),
            ProjectInfo(id: "4", name: "delta"),
            ProjectInfo(id: "5", name: "alpha"),
        ]
        #expect(ProjectSorting.sort(projects, pinned: [], by: .computerOrder).map(\.id) == ["1", "2", "3", "4", "5"])
        #expect(ProjectSorting.sort(projects, pinned: [], by: .name).map(\.id) == ["2", "5", "1", "4", "3"])
        #expect(ProjectSorting.sort(projects, pinned: ["3"], by: .name).map(\.id) == ["3", "2", "5", "1", "4"])
        #expect(ProjectSorting.sort(projects, pinned: ["3"], by: .computerOrder).map(\.id) == ["3", "1", "2", "4", "5"])
    }
}
