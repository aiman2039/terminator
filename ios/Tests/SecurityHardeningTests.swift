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
