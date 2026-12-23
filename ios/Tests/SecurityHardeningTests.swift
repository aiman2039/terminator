import Foundation
import Testing
@testable import TerminatorRemote

struct SafeMarkdownTests {
    @Test func stripsLinksAndDangerousSchemes() {
        let rendered = SafeMarkdown.render("[trusted](https://evil.example) and [x](javascript:alert(1))")
        #expect(!SafeMarkdown.hasLinks(rendered))
        #expect(String(rendered.characters).contains("trusted"))
        #expect(!String(rendered.characters).contains("evil.example"))
    }

    @Test func keepsOrdinaryText() {
        let rendered = SafeMarkdown.render("**hello** `code`")
        #expect(!SafeMarkdown.hasLinks(rendered))
        #expect(String(rendered.characters).contains("hello"))
    }
}

struct TerminalClipboardPolicyTests {
    private let text = Data("hello".utf8)

    @Test func requiresFullControlAndOptIn() {
        #expect(TerminalClipboardPolicy.text(content: text, fullControl: false, optedIn: true) == nil)
        #expect(TerminalClipboardPolicy.text(content: text, fullControl: true, optedIn: false) == nil)
        #expect(TerminalClipboardPolicy.text(content: text, fullControl: true, optedIn: true) == "hello")
    }

    @Test func requiresValidUtf8WithinTheLimit() {
        #expect(TerminalClipboardPolicy.text(content: Data([0xFF, 0xFE]), fullControl: true, optedIn: true) == nil)
        #expect(TerminalClipboardPolicy.text(content: Data(), fullControl: true, optedIn: true) == nil)
        let tooBig = Data(repeating: 0x61, count: TerminalClipboardPolicy.maxBytes + 1)
        #expect(TerminalClipboardPolicy.text(content: tooBig, fullControl: true, optedIn: true) == nil)
    }
}

struct RelaySocketHardeningTests {
    @Test func sessionIsEphemeralCookieFreeAndTls12() {
        let config = RelaySocket.configuration()
        #expect(config.httpCookieStorage == nil)
        #expect(config.urlCredentialStorage == nil)
        #expect(config.urlCache == nil)
        #expect(!config.httpShouldSetCookies)
        #expect(config.httpCookieAcceptPolicy == .never)
        #expect(config.requestCachePolicy == .reloadIgnoringLocalAndRemoteCacheData)
        #expect(config.tlsMinimumSupportedProtocolVersion == .TLSv12)
    }

    @Test func redirectsAreRefused() {
        let blocker = RedirectBlocker()
        let url = URL(string: "https://attacker.example/")!
        let response = HTTPURLResponse(url: url, statusCode: 302, httpVersion: nil, headerFields: nil)!
        let task = URLSession.shared.dataTask(with: url)
        var called = false
        var allowed: URLRequest?
        blocker.urlSession(
            URLSession.shared,
            task: task,
            willPerformHTTPRedirection: response,
            newRequest: URLRequest(url: url)
        ) { request in
            called = true
            allowed = request
        }
        #expect(called)
        #expect(allowed == nil)
    }
}

struct PrivacyCoverPolicyTests {
    @Test func coversInactiveAndBackgroundButNotActive() {
        #expect(PrivacyCoverPolicy.covers(active: false))
        #expect(!PrivacyCoverPolicy.covers(active: true))
    }
}

struct AppLockStateTests {
    private func backgrounded(paired: Bool = true) -> AppLockState {
        var state = AppLockState()
        state.enteredBackground(paired: paired)
        return state
    }

    @Test func coldStartInactivePhasesAndNoPairingDoNotLock() {
        var fresh = AppLockState()
        let coldAsk = fresh.becameActive(approved: false)
        #expect(!coldAsk && !fresh.locked)
        // Control Center: active again without a background phase.
        let againAsk = fresh.becameActive(approved: true)
        #expect(!againAsk && !fresh.locked)
        var unpaired = backgrounded(paired: false)
        let unpairedAsk = unpaired.becameActive(approved: false)
        #expect(!unpairedAsk && !unpaired.locked)
    }

    @Test func returnFromBackgroundStaysLockedUntilApproval() {
        var state = backgrounded()
        #expect(state.locked)
        let asked = state.becameActive(approved: false)
        #expect(asked && state.locked && state.prompting)
        let unlocked = state.finished(approved: true, epoch: state.epoch)
        #expect(unlocked && !state.locked)
    }

    @Test func cancelledFaceIdDoesNotLoopAndRetryAsksAgain() {
        var state = backgrounded()
        _ = state.becameActive(approved: false)
        // The Face ID sheet closes: active again, before or after the result.
        let early = state.becameActive(approved: false)
        #expect(!early)
        let unlocked = state.finished(approved: false, epoch: state.epoch)
        #expect(!unlocked && state.locked)
        let late = state.becameActive(approved: false)
        #expect(!late && state.locked)
        let retry = state.retry()
        let doubleTap = state.retry()
        #expect(retry && !doubleTap)
    }

    @Test func approvalFromBeforeANewBackgroundPhaseIsDropped() {
        var state = backgrounded()
        _ = state.becameActive(approved: false)
        let old = state.epoch
        state.enteredBackground(paired: true)
        let unlocked = state.finished(approved: true, epoch: old)
        #expect(!unlocked && state.locked)
        let asked = state.becameActive(approved: false)
        #expect(asked)
    }

    @Test func approvalFromAnotherPromptUnlocks() {
        var state = backgrounded()
        let asked = state.becameActive(approved: true)
        #expect(!asked && !state.locked)
    }
}

struct PastedInputTests {
    @Test func textWithALineBreakOrControlFollowsThePasteRules() {
        for text in ["ls\nrm x\n", "ls\n", "a\rb", "\r\n", "x\u{3}", "x\u{1b}[201~", "\u{1b}[201~\nls\n"] {
            #expect(PasteText.isPastedInput(text.utf8), "\(text.debugDescription)")
        }
    }

    @Test func keysAndPlainTextStayTyped() {
        for text in ["", "\n", "\r", "\u{3}", "\u{1b}", "\u{1b}\r", "\u{1b}[A", "\u{1b}[13;2u", "hello world", "日本語", "👩‍👩‍👧", "a\tb"] {
            #expect(!PasteText.isPastedInput(text.utf8), "\(text.debugDescription)")
        }
    }
}

#if canImport(UIKit)
import UIKit

struct LocalPasteboardTests {
    @Test func copiesStayOnThisIphoneAndExpire() {
        let now = Date(timeIntervalSince1970: 1000)
        let options = LocalPasteboard.options(now: now)
        #expect(options[.localOnly] as? Bool == true)
        #expect(options[.expirationDate] as? Date == now.addingTimeInterval(LocalPasteboard.lifetime))
    }
}
#endif
