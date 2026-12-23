import ActivityKit
import SwiftUI
import UIKit
import UserNotifications

struct SettingsView: View {
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @State private var pushOn = PushRegistration.enabled
    @State private var permissionStatus: UNAuthorizationStatus = .notDetermined
    @State private var permissionError: String?
    @State private var forgetting: HostClient?
    @State private var pairing = false
    @AppStorage(TerminalClipboardPolicy.optInKey) private var terminalClipboard = false
    @AppStorage(ProgressActivityController.enabledKey) private var progressActivity = false

    var body: some View {
        NavigationStack {
            List {
                policySection
                computersSection
                notificationsSection
                linksSection
                securitySection
            }
            .listStyle(.insetGrouped)
            .background(Theme.groupedBackground)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .frame(minHeight: Theme.tapTarget)
                }
            }
            .sheet(isPresented: $pairing) {
                PairView()
                    .environmentObject(hosts)
            }
            .confirmationDialog(
                "Forget \(forgetting?.name ?? "this computer")?",
                isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }),
                titleVisibility: .visible
            ) {
                Button("Forget pairing", role: .destructive) { forget() }
            } message: {
                Text("You'll also need to remove this iPhone in Terminator on the computer.")
            }
            .task { await refreshPermission() }
            .onAppear { hosts.syncPolicy() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active { Task { await refreshPermission() } }
            }
        }
    }

    // MARK: Sections

    @ViewBuilder private var policySection: some View {
        if hosts.policySyncFailed {
            Section {
                InlineBanner(
                    text: "Notice text is off in notifications because the managed policy could not be shared with the notification service.",
                    icon: "exclamationmark.triangle.fill",
                    tone: .warning
                )
                .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                .listRowBackground(Color.clear)
            }
        }
        let policy = ManagedPolicy.load()
        if policy.managed {
            Section {
                if let failure = policy.failure {
                    Text("Managed policy is invalid and fails closed: \(failure)")
                        .foregroundStyle(Theme.danger)
                        .font(.footnote)
                }
                ForEach(Self.policyLines(policy), id: \.self) { line in
                    Text(line)
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            } header: {
                SectionHeader(title: "Managed by your organization")
            }
        }
    }

    private var computersSection: some View {
        Section {
            ForEach(hosts.hosts) { host in
                HostSettingsRow(host: host) { forgetting = host }
                    .listRowInsets(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))
            }
            Button {
                pairing = true
            } label: {
                Label("Pair another computer", systemImage: "plus.circle")
                    .frame(minHeight: Theme.tapTarget)
            }
            .disabled(pairingDisabled)
            .accessibilityHint("Opens the QR code scanner.")
        } header: {
            SectionHeader(title: "Computer access")
        } footer: {
            Text("Each computer has its own key on this iPhone. Access scope is set on the computer.")
                .font(.footnote)
                .foregroundStyle(Theme.textSecondary)
        }
    }

    private var notificationsSection: some View {
        Section {
            Toggle("Notifications", isOn: $pushOn)
                .frame(minHeight: Theme.tapTarget)
                .onChange(of: pushOn) { _, on in setPush(on) }
            if permissionStatus == .denied || permissionError != nil {
                InlineBanner(
                    text: permissionError ?? "Notifications are off in iPhone Settings. Turn them on to get alerts.",
                    icon: "bell.slash.fill",
                    tone: .warning,
                    actionTitle: "Open Settings",
                    action: { PushRegistration.openSystemSettings() }
                )
                .listRowInsets(EdgeInsets(top: 4, leading: 8, bottom: 8, trailing: 8))
                .listRowBackground(Color.clear)
            } else if pushOn, let registrationError = PushRegistration.registrationError {
                InlineBanner(
                    text: "Push registration failed: \(registrationError)",
                    icon: "exclamationmark.triangle.fill",
                    tone: .warning,
                    actionTitle: "Retry",
                    action: {
                        PushRegistration.recordRegistrationSuccess()
                        UIApplication.shared.registerForRemoteNotifications()
                    }
                )
                .listRowInsets(EdgeInsets(top: 4, leading: 8, bottom: 8, trailing: 8))
                .listRowBackground(Color.clear)
            }
            Toggle("Show progress on Lock Screen", isOn: $progressActivity)
                .frame(minHeight: Theme.tapTarget)
            Text(progressActivityHint)
                .font(.footnote)
                .foregroundStyle(Theme.textSecondary)
        } header: {
            SectionHeader(title: "Notifications")
        } footer: {
            Text("Alerts are encrypted on the computer. Notice text shows only if you allow it there. If notice text is on, iPhone can show it on the lock screen and in notification previews.")
                .font(.footnote)
                .foregroundStyle(Theme.textSecondary)
        }
    }

    private var linksSection: some View {
        Section {
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Label("Web links", systemImage: "safari")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                    Text("http and https links open with the system browser, so Universal Links open their app. Local addresses (localhost, 127.0.0.1, ::1, 0.0.0.0) never open Safari on this iPhone.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0))
            .listRowBackground(Color.clear)
            if links.preferences.trustedSchemes.isEmpty {
                Text("No trusted link schemes. Other apps ask before they open.")
                    .font(.footnote)
                    .foregroundStyle(Theme.textSecondary)
            } else {
                ForEach(links.preferences.trustedSchemes.sorted(), id: \.self) { scheme in
                    HStack {
                        Text("\(scheme)://")
                            .font(.system(.footnote, design: .monospaced))
                            .foregroundStyle(Theme.textPrimary)
                        Spacer()
                        Button("Remove") { links.untrust(scheme) }
                            .buttonStyle(.borderless)
                    }
                    .frame(minHeight: Theme.tapTarget)
                }
            }
        } header: {
            SectionHeader(title: "Links")
        } footer: {
            Text("Trusted link schemes open without a question. Unknown or dangerous schemes always ask, and links never allow or deny a permission from the iPhone.")
                .font(.footnote)
                .foregroundStyle(Theme.textSecondary)
        }
    }

    private var securitySection: some View {
        Section {
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Label("Face ID protects the key of this iPhone", systemImage: "faceid")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                    Text("The app asks for Face ID once each time you open it or return to it, and stays locked until you approve. Terminals, chats and reviews use that approval until you leave the app. Each Allow once or Deny answer asks again. If you change Face ID, pair again.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0))
            .listRowBackground(Color.clear)
            Toggle("Allow terminals to set the clipboard", isOn: $terminalClipboard)
                .frame(minHeight: Theme.tapTarget)
            Text("Off by default. When on, a Full control terminal may use OSC 52 to copy valid text up to 64 KiB to this iPhone's local clipboard. Reading the clipboard from a terminal stays blocked.")
                .font(.footnote)
                .foregroundStyle(Theme.textSecondary)
        } header: {
            SectionHeader(title: "Security")
        }
    }

    private var progressActivityHint: String {
        if progressActivity && !ActivityAuthorizationInfo().areActivitiesEnabled {
            return "Live Activities are off in iPhone Settings for Terminator Remote."
        }
        return "Shows counts only, never text, while an agent works: Working, Needs you and Swarm progress."
    }

    private var pairingDisabled: Bool {
        let policy = ManagedPolicy.load()
        return policy.relay.disabled || policy.failure != nil
    }

    // MARK: Actions

    private func refreshPermission() async {
        permissionStatus = await PushRegistration.authorizationStatus()
        switch permissionStatus {
        case .denied:
            if pushOn { pushOn = false }
        case .authorized, .provisional, .ephemeral:
            permissionError = nil
        default:
            break
        }
    }

    private func forget() {
        guard let host = forgetting else { return }
        forgetting = nil
        let lastHostPush = hosts.hosts.count == 1 && pushOn
        Task {
            if lastHostPush {
                await PushRegistration.disable()
            }
            await hosts.forget(host)
            Announce.say("Computer forgotten.")
            if hosts.hosts.isEmpty { dismiss() }
        }
    }

    private func setPush(_ on: Bool) {
        if on {
            permissionError = nil
            Task {
                let granted = await PushRegistration.enable()
                await refreshPermission()
                if !granted {
                    pushOn = false
                    permissionError = "Notifications were not allowed. Open Settings and turn on Notifications for Terminator Remote."
                    Announce.say(permissionError ?? "")
                }
            }
        } else {
            pushOn = false
            permissionError = nil
            Task {
                await PushRegistration.disable()
                await refreshPermission()
            }
        }
    }

    /// Plain lines that show the effective managed policy.
    static func policyLines(_ policy: ManagedPolicy) -> [String] {
        var lines: [String] = []
        if policy.relay.disabled {
            lines.append("Relay connections: disabled")
        } else {
            if let url = policy.relay.managedURL {
                lines.append("Managed relay: \(url)")
            }
            if policy.relay.requireManaged {
                lines.append("Managed relay: required")
            }
        }
        if !policy.relay.allowHosts.isEmpty {
            lines.append("Allowed relay hosts: \(policy.relay.allowHosts.joined(separator: ", "))")
        }
        if !policy.relay.allowURLs.isEmpty {
            lines.append("Allowed relay URLs: \(policy.relay.allowURLs.joined(separator: ", "))")
        }
        if !policy.relay.denyHosts.isEmpty {
            lines.append("Denied relay hosts: \(policy.relay.denyHosts.joined(separator: ", "))")
        }
        if !policy.relay.denyURLs.isEmpty {
            lines.append("Denied relay URLs: \(policy.relay.denyURLs.joined(separator: ", "))")
        }
        if policy.disablePhonePage {
            lines.append("Phone page: disabled")
        }
        if policy.disableTerminal {
            lines.append("Terminal access: disabled")
        }
        if policy.terminalControlMinutes > 0 {
            lines.append("Full control expires after \(policy.terminalControlMinutes) minutes")
        }
        if policy.disableNoticeText {
            lines.append("Notice text: off")
        }
        return lines
    }

    static func scopeText(_ scope: String) -> String {
        switch scope {
        case "view": return "View terminals"
        case "control": return "Full control"
        default: return "Notices only"
        }
    }
}

/// One computer block: access scope, connection details disclosure and Forget.
private struct HostSettingsRow: View {
    @ObservedObject var host: HostClient
    let onForget: () -> Void
    @State private var detailsExpanded = false
    @State private var renaming = false
    @State private var newName = ""
    @State private var renameError: String?

    private var access: (text: String, icon: String, tone: Tone) {
        if let scope = host.hostsInfo?.scope {
            switch scope {
            case "control":
                return ("Full control", "lock.open.fill", .success)
            case "view":
                return ("View terminals", "eye", .info)
            default:
                return ("Notices only", "bell", .neutral)
            }
        }
        if host.terminalAccess {
            return ("Terminal access on", "antenna.radiowaves.left.and.right", .info)
        }
        return ("Notices only", "bell", .neutral)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    nameBlock
                    Spacer(minLength: 4)
                    accessBadge
                }
                VStack(alignment: .leading, spacing: 6) {
                    nameBlock
                    accessBadge
                }
            }
            Text("Change this access scope on the computer.")
                .font(.footnote)
                .foregroundStyle(Theme.textSecondary)
            DisclosureGroup(isExpanded: $detailsExpanded) {
                VStack(alignment: .leading, spacing: 8) {
                    DetailRow(label: "Relay", value: host.pairing.relayURL.host() ?? host.pairing.relayURL.absoluteString)
                    DetailRow(label: "Room", value: host.pairing.roomId)
                    DetailRow(label: "Fingerprint", value: PairingLink.fingerprintText(host.pairing.daemonFingerprint))
                    DetailRow(label: "This iPhone", value: host.pairing.deviceName)
                    DetailRow(label: "Paired", value: host.pairing.pairedAt.formatted(date: .abbreviated, time: .shortened))
                }
                .padding(.top, 8)
            } label: {
                Label("Connection details", systemImage: "key")
                    .font(.subheadline.weight(.semibold))
                    .frame(minHeight: Theme.tapTarget)
            }
            .accessibilityHint(detailsExpanded ? "Hides relay, room and key." : "Shows relay, room and key.")
            if let renameError {
                Text(renameError)
                    .font(.footnote)
                    .foregroundStyle(Theme.danger)
            }
            Button {
                newName = host.customName ?? ""
                renaming = true
            } label: {
                Label("Rename", systemImage: "pencil").frame(maxWidth: .infinity)
            }
            .buttonStyle(SecondaryButtonStyle(fullWidth: true))
            .accessibilityHint("Changes the name of this computer on this iPhone.")
            .alert("Rename computer", isPresented: $renaming) {
                TextField(host.pairing.computerName, text: $newName)
                Button("Save") { rename() }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("The name stays on this iPhone. Leave it empty to use \(host.pairing.computerName).")
            }
            Button("Forget pairing", role: .destructive) { onForget() }
                .buttonStyle(DestructiveButtonStyle(fullWidth: true))
                .accessibilityHint("Removes the pairing on this iPhone and its push secrets.")
        }
        .padding(.vertical, 2)
    }

    private func rename() {
        do {
            try host.rename(newName)
            renameError = nil
            Announce.say("Computer name is \(host.name).")
        } catch {
            renameError = "The name could not be saved."
            Announce.say(renameError ?? "")
        }
    }

    private var nameBlock: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(host.name)
                .font(.headline)
                .foregroundStyle(Theme.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
            if let block = host.pairing.blocked {
                Text(block.title)
                    .font(.caption)
                    .foregroundStyle(Theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var accessBadge: some View {
        StatusBadge(text: access.text, icon: access.icon, tone: access.tone)
    }
}
