import SwiftUI
import UIKit

/// One link prompt: loopback/custom-scheme/hidden-target confirmation or an error.
struct LinkPrompt: Identifiable {
    enum Kind {
        case local(URL)
        case custom(URL, scheme: String)
        /// A terminal link whose visible text is not where it goes.
        case hidden(URL, shown: String)
        case error(String)
    }

    let id = UUID()
    let kind: Kind
}

/// Shows link prompts and routes `terminator://` links into the app.
/// A link never allows or denies a permission prompt and never sends text.
@MainActor
final class LinkCoordinator: ObservableObject {
    @Published var prompt: LinkPrompt?
    @Published var toast: String?
    @Published var preferences = LinkPreferences.load()
    /// Set by RootView: switches host and pushes the route.
    var onRoute: ((AppRoute) -> Void)?

    var router: LinkRouter { LinkRouter(preferences: preferences) }

    func open(_ url: URL, project: String? = nil, room: String? = nil) {
        apply(router.route(url), project: project, room: room)
    }

    /// Long-press/selection text: a URL or `path:line`. Returns false when
    /// the text is not a link.
    @discardableResult
    func openText(_ text: String, project: String? = nil, room: String? = nil) -> Bool {
        guard let decision = router.routeText(text, project: project, room: room) else {
            return false
        }
        apply(decision, project: project, room: room)
        return true
    }

    /// A tapped terminal link. `shown` is the visible text of an OSC 8 link
    /// (nil for a link found in the text itself); a different target asks.
    func openTerminalLink(_ target: String, shown: String?, project: String?, room: String?) -> Bool {
        guard let decision = router.routeTerminalLink(target, shown: shown, project: project, room: room) else {
            return false
        }
        apply(decision, project: project, room: room)
        return true
    }

    private func apply(_ decision: LinkDecision, project: String?, room: String?) {
        switch decision {
        case .ignore:
            return
        case let .browser(url), let .custom(url):
            UIApplication.shared.open(url) { [weak self] opened in
                if !opened { self?.showToast("No app opens this link.") }
            }
        case let .local(url):
            prompt = LinkPrompt(kind: .local(url))
        case let .askCustom(url, scheme):
            prompt = LinkPrompt(kind: .custom(url, scheme: scheme))
        case let .confirmHidden(url, shown):
            prompt = LinkPrompt(kind: .hidden(url, shown: shown))
        case let .route(route):
            onRoute?(route)
        case let .file(ref):
            let filled = FileReference(
                project: ref.project ?? project,
                room: ref.room ?? room,
                path: ref.path,
                line: ref.line,
                column: ref.column
            )
            onRoute?(AppRoute(
                room: filled.room,
                destination: .file(
                    project: filled.project, path: filled.path, line: filled.line,
                    column: filled.column
                )
            ))
        case let .invalid(message):
            prompt = LinkPrompt(kind: .error(message))
        }
    }

    func trust(_ scheme: String) {
        guard !LinkPreferences.isDangerous(scheme) else {
            showToast("\(scheme) links always ask before opening.")
            return
        }
        preferences.trust(scheme)
        preferences.save()
        showToast("\(scheme) links are trusted.")
    }

    func untrust(_ scheme: String) {
        preferences.remove(scheme)
        preferences.save()
    }

    func copy(_ url: URL) {
        UIPasteboard.general.string = url.absoluteString
        showToast("Link copied.")
    }

    func showToast(_ text: String) {
        toast = text
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            if self?.toast == text { self?.toast = nil }
        }
    }

    /// A SwiftUI `OpenURLAction` for text and terminal links in one context.
    func openURLAction(project: String?, room: String?) -> OpenURLAction {
        OpenURLAction { [weak self] url in
            Task { @MainActor in self?.open(url, project: project, room: room) }
            return .handled
        }
    }
}

/// Confirmation and error cards for links that do not open directly.
struct LinkPromptView: View {
    @EnvironmentObject private var links: LinkCoordinator
    let prompt: LinkPrompt
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 16) {
                content
                Spacer(minLength: 0)
            }
            .padding(20)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium])
    }

    @ViewBuilder private var content: some View {
        switch prompt.kind {
        case let .local(url):
            Label("Local address", systemImage: "desktopcomputer")
                .font(.headline)
            Text("This address runs on the computer, not on this iPhone. It never opens Safari here.")
                .font(.footnote)
                .foregroundStyle(.secondary)
            Text(url.absoluteString)
                .font(.system(.callout, design: .monospaced))
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
            Button {
                links.copy(url)
                dismiss()
            } label: {
                Label("Copy Link", systemImage: "doc.on.doc").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            Text("Open it in a terminal or browser on the computer.")
                .font(.caption)
                .foregroundStyle(.secondary)
        case let .custom(url, scheme):
            Label("Open \(scheme) link?", systemImage: "arrow.up.right.square")
                .font(.headline)
            Text(url.absoluteString)
                .font(.system(.callout, design: .monospaced))
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
            if !LinkPreferences.isDangerous(scheme) {
                Button {
                    links.trust(scheme)
                    UIApplication.shared.open(url)
                    dismiss()
                } label: {
                    Label("Always Allow \(scheme) Links", systemImage: "checkmark.shield")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
            }
            Button {
                links.copy(url)
                dismiss()
            } label: {
                Label("Copy Link", systemImage: "doc.on.doc").frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
            Button {
                UIApplication.shared.open(url)
                dismiss()
            } label: {
                Label("Open", systemImage: "arrow.up.right").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            Text(
                LinkPreferences.isDangerous(scheme)
                    ? "This scheme always asks before opening."
                    : "Other apps can open when you tap Open. Trusted schemes skip this question in Settings."
            )
            .font(.caption)
            .foregroundStyle(.secondary)
        case let .hidden(url, shown):
            Label("Open this link?", systemImage: "exclamationmark.triangle")
                .font(.headline)
            Text("The terminal shows different text than where this link goes.")
                .font(.footnote)
                .foregroundStyle(.secondary)
            Text("Shown: \(shown.isEmpty ? "(no text)" : shown)")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .lineLimit(3)
            Text(url.absoluteString)
                .font(.system(.callout, design: .monospaced))
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
                .accessibilityLabel("Opens \(url.absoluteString)")
            Button {
                links.copy(url)
                dismiss()
            } label: {
                Label("Copy Link", systemImage: "doc.on.doc").frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
            Button {
                UIApplication.shared.open(url)
                dismiss()
            } label: {
                Label("Open", systemImage: "arrow.up.right").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
        case let .error(message):
            Label("Link not opened", systemImage: "exclamationmark.triangle")
                .font(.headline)
                .foregroundStyle(.orange)
            Text(message).foregroundStyle(.secondary)
        }
    }

    private var title: String {
        switch prompt.kind {
        case .local: return "Local Link"
        case .custom, .hidden: return "Open Link"
        case .error: return "Link"
        }
    }
}
