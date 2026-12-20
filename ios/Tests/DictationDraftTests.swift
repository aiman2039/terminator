import Testing
@testable import TerminatorRemote

struct DictationDraftTests {
    @Test func mergesTranscriptOntoBase() {
        var dictated = DictationDraft()
        dictated.begin(draft: "Hello")
        #expect(dictated.apply("world") == "Hello world")
        #expect(dictated.apply("world again") == "Hello world again")
    }

    @Test func dictatedValueIsNotAUserEdit() {
        var dictated = DictationDraft()
        dictated.begin(draft: "")
        #expect(!dictated.isUserEdit(""))
        let next = dictated.apply("one two")
        #expect(next == "one two")
        #expect(!dictated.isUserEdit("one two"))
    }

    @Test func typingWhileDictatingIsAUserEdit() {
        var dictated = DictationDraft()
        dictated.begin(draft: "")
        _ = dictated.apply("one")
        #expect(dictated.isUserEdit("one!"))
    }

    @Test func resultsAfterEndAreDropped() {
        var dictated = DictationDraft()
        dictated.begin(draft: "base")
        _ = dictated.apply("partial")
        dictated.end()
        #expect(dictated.apply("final text") == nil)
        #expect(!dictated.isUserEdit("anything"))
        #expect(!dictated.active)
    }

    @Test func finalResultAppliesWhileSessionIsActive() {
        // The final result lands in the same update that ends listening; the
        // session flag, not listening, decides whether it is applied.
        var dictated = DictationDraft()
        dictated.begin(draft: "")
        _ = dictated.apply("almost")
        #expect(dictated.apply("almost done") == "almost done")
    }
}
