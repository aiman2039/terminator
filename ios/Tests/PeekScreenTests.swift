import Testing
@testable import TerminatorRemote

struct PeekScreenTests {
    @Test func aWideScreenFitsAndANarrowOneIsNotEnlarged() {
        // 100 columns are 602 points wide at size 10.
        let size = PeekScreen.fit(width: 602, at: 10, available: 361)
        #expect(size == 5.9)
        #expect(602 * size / 10 <= 361)
        #expect(PeekScreen.fit(width: 60, at: 10, available: 361) == PeekScreen.largestFit)
        #expect(PeekScreen.fit(width: 9000, at: 10, available: 361) == PeekScreen.sizeRange.lowerBound)
        #expect(PeekScreen.fit(width: 0, at: 10, available: 361) == PeekScreen.largestFit)
        #expect(PeekScreen.fit(width: 602, at: 10, available: -16) == PeekScreen.largestFit)
    }

    @Test func trailingSpaceDoesNotWidenTheScreen() {
        #expect(PeekScreen.trimmed("  a b   \n\n c\t\n   \n\n") == "  a b\n\n c")
        #expect(PeekScreen.trimmed(" \n ") == "")
    }

    @Test func aPinchedSizeStaysInRange() {
        #expect(PeekScreen.clamp(1) == 5)
        #expect(PeekScreen.clamp(100) == 28)
        #expect(PeekScreen.clamp(.nan) == PeekScreen.largestFit)
    }
}
