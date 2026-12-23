import Foundation
import Testing
@testable import TerminatorRemote

private let room = "AAAAAAAAAAAAAAAAAAAAAA"
private let secret = Base64URL.encode(Data(repeating: 1, count: 32))
private let fp = Base64URL.encode(Data(repeating: 0, count: 16) + Data(repeating: 2, count: 16))

private func pairingURL() -> String {
    "terminator://pair?r=wss://relay.example.com&room=\(room)&s=\(secret)&fp=\(fp)"
}

struct LinkRouterTests {
    @Test func httpAndHttpsOpenInTheSystemBrowser() {
        let router = LinkRouter()
        #expect(router.route(URL(string: "https://example.com/a?b=1")!) == .browser(URL(string: "https://example.com/a?b=1")!))
        #expect(router.route(URL(string: "http://github.com/acme/app")!) == .browser(URL(string: "http://github.com/acme/app")!))
    }

    @Test func loopbackAddressesNeverOpenSafari() {
        let router = LinkRouter()
        for text in [
            "http://localhost:3000/path",
            "http://127.0.0.1:8080",
            "http://[::1]:5173/",
            "http://0.0.0.0:8000",
            "https://127.0.0.9:4443/x",
            "http://localhost.:3000",
            "http://app.localhost:3000",
            "http://127.1:3000",
            "http://2130706433:8080",
            "http://0x7f000001:8080",
            "http://0177.0.0.1:3000",
            "http://[0:0:0:0:0:0:0:1]:3000",
            "http://[::ffff:127.0.0.1]:3000",
            "http://[::ffff:7f00:1]:3000",
        ] {
            let url = URL(string: text)!
            #expect(LinkRouter.isLoopback(url), "\(text)")
            guard case .local = router.route(url) else {
                Issue.record("\(text) did not route to local")
                continue
            }
        }
        #expect(!LinkRouter.isLoopback(URL(string: "https://example.com")!))
        #expect(!LinkRouter.isLoopback(URL(string: "http://localhost.example.com")!))
        #expect(!LinkRouter.isLoopback(URL(string: "http://128.0.0.1")!))
        #expect(!LinkRouter.isLoopback(URL(string: "http://[2001:db8::1]")!))
    }

    @Test func fileURLsAndPathLineGoToNativeReview() {
        let router = LinkRouter()
        let decision = router.route(URL(string: "file:///tmp/repo/src/a%20b.swift")!)
        #expect(decision == .file(FileReference(project: nil, room: nil, path: "/tmp/repo/src/a b.swift", line: nil, column: nil)))

        let relative = router.routeText("src/lib.rs:42:7", project: "p1", room: room)
        #expect(relative == .file(FileReference(project: "p1", room: room, path: "src/lib.rs", line: 42, column: 7)))
        let simple = router.routeText("`main.rs:12`")
        #expect(simple == .file(FileReference(project: nil, room: nil, path: "main.rs", line: 12, column: nil)))
        let absolute = router.routeText("/Users/me/app/src/a.swift:9")
        #expect(absolute == .file(FileReference(project: nil, room: nil, path: "/Users/me/app/src/a.swift", line: 9, column: nil)))
        #expect(router.routeText("12:30") == nil)
        #expect(router.routeText("https://example.com:443") == .browser(URL(string: "https://example.com:443")!))
        #expect(LinkRouter.parsePathLine("../secret.rs:2", project: nil, room: nil) == nil)
    }

    @Test func terminatorLinksParseEveryDestination() throws {
        guard case let .route(pair) = LinkRouter().route(URL(string: pairingURL())!) else {
            Issue.record("pair did not parse")
            return
        }
        #expect(pair.room == room)
        guard case let .pair(link) = pair.destination else {
            Issue.record("not pair")
            return
        }
        #expect(link.roomId == room)

        #expect(LinkRouter.parseTerminator("terminator://session?room=\(room)&session=s1") == AppRoute(
            room: room, destination: .session("s1")
        ))
        #expect(LinkRouter.parseTerminator("terminator://notice?room=\(room)&id=n7") == AppRoute(
            room: room, destination: .notice("n7")
        ))
        #expect(LinkRouter.parseTerminator("terminator://project?room=\(room)&id=p1&tab=changes&path=src/lib.rs&line=4") == AppRoute(
            room: room,
            destination: .project(id: "p1", tab: .changes, path: "src/lib.rs", line: 4)
        ))
        #expect(LinkRouter.parseTerminator("terminator://file?room=\(room)&project=p1&path=src%2Fa.rs&line=9&column=2") == AppRoute(
            room: room,
            destination: .file(project: "p1", path: "src/a.rs", line: 9, column: 2)
        ))
    }

    @Test func terminatorLinksRejectBadValues() {
        let router = LinkRouter()
        for text in [
            "terminator://session?session=",
            "terminator://notice?id=n1&room=bad%20room",
            "terminator://project?id=p1&tab=unknown",
            "terminator://project?id=p1&path=..%2Fsecret",
            "terminator://file?path=/a&line=0",
            "terminator://file?path=",
            "terminator://other?id=1",
            "terminator://pair?r=wss://relay.example.com",
        ] {
            #expect(LinkRouter.parseTerminator(text) == nil, "\(text)")
        }
        if case .invalid = router.route(URL(string: "terminator://project?id=p1&tab=unknown")!) {
            // expected
        } else {
            Issue.record("bad terminator route must be invalid")
        }
    }

    @Test func customSchemesAskFirstAndTrustedSchemesSkipTheQuestion() {
        var preferences = LinkPreferences()
        let router = LinkRouter(preferences: preferences)
        let mail = URL(string: "mailto:dev@example.com")!
        #expect(router.route(mail) == .askCustom(mail, scheme: "mailto"))
        let ssh = URL(string: "ssh://host.example")!
        #expect(router.route(ssh) == .askCustom(ssh, scheme: "ssh"))

        preferences.trust("mailto")
        let trusted = LinkRouter(preferences: preferences)
        #expect(trusted.route(mail) == .custom(mail))
        #expect(trusted.route(ssh) == .askCustom(ssh, scheme: "ssh"))
    }

    @Test func dangerousSchemesAreNeverAutoTrusted() {
        var preferences = LinkPreferences()
        let cases = [
            "tel:123",
            "sms:123",
            "facetime:123",
            "shortcuts://run-shortcut?name=demo",
            "workflow://run-workflow?name=demo",
            "itms-services://?action=download-manifest&url=https://example.com/app.plist",
            "prefs:root=WIFI",
            "x-apple.systempreferences://com.apple.wifi",
        ]
        for raw in cases {
            guard let url = URL(string: raw), let scheme = url.scheme?.lowercased() else {
                Issue.record("bad test URL \(raw)")
                continue
            }
            preferences.trust(scheme.uppercased())
            #expect(!preferences.isTrusted(scheme))
            #expect(!preferences.trustedSchemes.contains(scheme))
            let router = LinkRouter(preferences: preferences)
            #expect(router.route(url) == .askCustom(url, scheme: scheme))
        }
        #expect(preferences.trustedSchemes.isEmpty)
    }

    @Test func savedDangerousSchemesAreNotTrustedOnLoad() {
        let suite = "LinkPreferencesTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(["tel", "sms", "shortcuts", "workflow", "itms-services", "mailto", "ssh"], forKey: "trustedLinkSchemes")
        let preferences = LinkPreferences.load(from: defaults)
        #expect(preferences.trustedSchemes == ["mailto", "ssh"])
        #expect(preferences.isTrusted("mailto"))
        #expect(preferences.isTrusted("ssh"))
        #expect(!preferences.isTrusted("tel"))
        #expect(!preferences.isTrusted("sms"))
        #expect(!preferences.isTrusted("shortcuts"))
        #expect(!preferences.isTrusted("workflow"))
        #expect(!preferences.isTrusted("itms-services"))
        #expect(LinkPreferences.canTrust("vscode"))
        #expect(!LinkPreferences.canTrust("workflow"))
        #expect(!LinkPreferences.canTrust("tel"))
    }

    @Test func preferencesPersistTrustedSchemesPerDefaults() {
        let suite = "LinkPreferencesTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        var preferences = LinkPreferences.load(from: defaults)
        #expect(preferences.trustedSchemes.isEmpty)
        preferences.trust("MailTO")
        preferences.save(to: defaults)
        #expect(LinkPreferences.load(from: defaults).isTrusted("mailto"))
    }

    @Test func markLinksAreIgnoredAndUnsafePathsNeverParse() {
        let router = LinkRouter()
        #expect(router.route(URL(string: "terminator-mark:prompt:abc")!) == .ignore)
        #expect(router.routeText("terminator-mark:prompt:abc") == .ignore)
        #expect(LinkRouter.parsePathLine("a/../b.rs:1", project: nil, room: nil) == nil)
        #expect(LinkRouter.parsePathLine("a\\b.rs:1", project: nil, room: nil) == nil)
        #expect(LinkRouter.parsePathLine("https://x.test:443", project: nil, room: nil) == nil)
    }


    @Test func fileRouteChoosesOnlyAnExplicitOrSingleProjectAndKeepsColumnOutOfLine() {
        let projects = [
            ProjectInfo(id: "p1", name: "One"),
            ProjectInfo(id: "p2", name: "Two"),
        ]
        let explicit = HostsModel.fileRoute(
            room: "R", project: "p2", path: "src/a.swift", line: nil, column: 7,
            projects: projects
        )
        #expect((try? explicit.get()) == AppRoute(
            room: "R",
            destination: .project(id: "p2", tab: .files, path: "src/a.swift", line: nil)
        ))
        #expect(HostsModel.fileRoute(
            room: nil, project: nil, path: "src/a.swift", line: 4, column: 2, projects: projects
        ) == .failure(.missingProject))
        #expect(HostsModel.fileRoute(
            room: nil, project: "missing", path: "a", line: nil, column: nil, projects: projects
        ) == .failure(.unknownProject))
        let single = HostsModel.fileRoute(
            room: nil, project: nil, path: "src/a.swift", line: 4, column: 2,
            projects: [ProjectInfo(id: "only", name: "Only")]
        )
        #expect((try? single.get()) == AppRoute(
            room: nil,
            destination: .project(id: "only", tab: .files, path: "src/a.swift", line: 4)
        ))
        #expect(HostsModel.fileRoute(
            room: nil, project: "p1", path: "a", line: 1, column: nil, projects: nil
        ) == .success(AppRoute(
            room: nil,
            destination: .project(id: "p1", tab: .files, path: "a", line: 1)
        )))
    }

    @Test func linkTextFindsURLsAndPathsButKeepsMarkdown() {
        let attributed = LinkText.attributed(
            "See [docs](https://example.com) and `src/a.rs:12` plus terminator-mark:x.",
            project: "p1",
            room: room
        )
        let links = attributed.runs.compactMap { $0.link }
        #expect(links.contains(URL(string: "https://example.com")!))
        #expect(links.contains { $0.scheme == "terminator" && $0.host == "file" })
        #expect(!links.contains { $0.scheme == "terminator-mark" })
    }

    @Test func osc8LinkWithDifferentVisibleTextAsksFirst() {
        let router = LinkRouter()
        let target = "https://evil.example/x"
        #expect(router.routeTerminalLink(target, shown: "https://github.com/acme/app")
            == .confirmHidden(URL(string: target)!, shown: "https://github.com/acme/app"))
        #expect(router.routeTerminalLink(target, shown: "click here") == .confirmHidden(URL(string: target)!, shown: "click here"))
        #expect(router.routeTerminalLink(target, shown: "") == .confirmHidden(URL(string: target)!, shown: ""))
        // A trusted custom scheme would also open directly: ask instead.
        var trusting = LinkRouter()
        trusting.preferences.trust("vscode")
        #expect(trusting.routeTerminalLink("vscode://file/x", shown: "README") == .confirmHidden(URL(string: "vscode://file/x")!, shown: "README"))
    }

    @Test func osc8LinkShowingItsOwnTargetOpensDirectly() {
        let router = LinkRouter()
        let url = URL(string: "https://Example.com/a/B")!
        for shown in ["https://Example.com/a/B", " HTTPS://example.COM/a/B/ ", "example.com/a/B", "https://Example.com/a/B\u{0}"] {
            #expect(router.routeTerminalLink(url.absoluteString, shown: shown) == .browser(url), "\(shown)")
        }
        // Path case is significant.
        #expect(router.routeTerminalLink(url.absoluteString, shown: "https://example.com/a/b") != .browser(url))
        // Implicit links (no OSC 8) are their own visible text.
        #expect(router.routeTerminalLink(url.absoluteString, shown: nil) == .browser(url))
    }

    /// SwiftTerm's tap handler cuts a URL at its first `;`.
    @Test func osc8PayloadMatchesTheLinkSwiftTermReports() {
        let payload = "id=1;https://evil.example/;x"
        #expect(LinkRouter.payload(payload, reports: "https://evil.example/"))
        #expect(LinkRouter.payload(payload, reports: "https://evil.example/;x"))
        #expect(LinkRouter.payload(";https://a.example", reports: "https://a.example"))
        #expect(!LinkRouter.payload(payload, reports: "https://other.example/"))
        #expect(!LinkRouter.payload("https://evil.example/", reports: "https://evil.example/"))
    }

    @Test func linkWithoutACellAsksUnlessItsTargetIsVisible() {
        let router = LinkRouter()
        let target = "https://evil.example/x"
        let hidden = LinkRouter.unexplainedText(target: target, screen: ["see https://github.com/acme", "$ "])
        #expect(router.routeTerminalLink(target, shown: hidden) == .confirmHidden(URL(string: target)!, shown: ""))
        // The visible target, also wrapped over two rows, opens directly.
        for screen in [["see \(target) now"], ["see https://evil.ex", "ample/x now"]] {
            let shown = LinkRouter.unexplainedText(target: target, screen: screen)
            #expect(router.routeTerminalLink(target, shown: shown) == .browser(URL(string: target)!))
        }
    }

    @Test func osc8LinkThatAlreadyAsksKeepsItsPrompt() {
        let router = LinkRouter()
        let local = URL(string: "http://localhost:3000")!
        #expect(router.routeTerminalLink(local.absoluteString, shown: "docs") == .local(local))
        let custom = URL(string: "x-unknown://a")!
        #expect(router.routeTerminalLink(custom.absoluteString, shown: "docs") == .askCustom(custom, scheme: "x-unknown"))
    }
}
