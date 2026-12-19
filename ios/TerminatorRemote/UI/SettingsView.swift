import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var hosts: HostsModel
    @Environment(\.dismiss) private var dismiss
    @State private var pushOn = PushRegistration.enabled
    @State private var forgetting: HostClient?
    @State private var pairing = false

    var body: some View {
        let policy = ManagedPolicy.load()
        NavigationStack {
            Form {
                if hosts.policySyncFailed {
                    Section {
                        Label(
                            "Notice text is off in notifications because the managed policy could not be shared with the notification service.",
                            systemImage: "exclamationmark.triangle"
                        )
                        .foregroundStyle(.orange)
                        .font(.footnote)
                    }
                }
                if policy.managed {
                    Section {
                        if let failure = policy.failure {
                            Text("Managed policy is invalid and fails closed: \(failure)")
                                .foregroundStyle(.red)
                        }
                        ForEach(Self.policyLines(policy), id: \.self) { line in
                            Text(line).font(.footnote).foregroundStyle(.secondary)
                        }
                    } header: {
                        Label("Managed by your organization", systemImage: "building.2")
                    }
                }
                ForEach(hosts.hosts) { host in
                    Section(host.name) {
                        let pairing = host.pairing
                        LabeledContent("Relay", value: pairing.relayURL.host() ?? pairing.relayURL.absoluteString)
                        LabeledContent("Room", value: pairing.roomId)
                        LabeledContent("Key", value: Self.fingerprint(pairing.daemonFingerprint))
                        LabeledContent("This iPhone", value: pairing.deviceName)
                        LabeledContent("Paired", value: pairing.pairedAt.formatted(date: .abbreviated, time: .shortened))
                        if let scope = host.hostsInfo?.scope {
                            LabeledContent("Access", value: Self.scopeText(scope))
                        }
                        Button("Forget pairing", role: .destructive) { forgetting = host }
                    }
                }
                Section {
                    Button("Pair another computer") { pairing = true }
                        .disabled(policy.relay.disabled || policy.failure != nil)
                } footer: {
                    Text("Each computer has its own key on this iPhone.")
                }
                Section {
                    Toggle("Notifications", isOn: $pushOn)
                        .onChange(of: pushOn) { _, on in setPush(on) }
                } footer: {
                    Text("Alerts are encrypted on the computer. Notice text shows only if you allow it there.")
                }
                Section {
                    Label("Face ID protects the key of this iPhone", systemImage: "faceid")
                    Text("The app asks for Face ID once each time it opens, and again for each terminal or chat you open. If you change Face ID, pair again.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            .onAppear { hosts.syncPolicy() }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .sheet(isPresented: $pairing) { PairView() }
            .confirmationDialog(
                "Forget this computer?",
                isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }),
                titleVisibility: .visible
            ) {
                Button("Forget pairing", role: .destructive) { forget() }
            } message: {
                Text("Also remove this iPhone on the computer.")
            }
        }
    }

    private func forget() {
        guard let host = forgetting else { return }
        if hosts.hosts.count == 1, pushOn { PushRegistration.disable() }
        hosts.forget(host)
        forgetting = nil
        if hosts.hosts.isEmpty { dismiss() }
    }

    private func setPush(_ on: Bool) {
        if on {
            Task { if !(await PushRegistration.enable()) { pushOn = false } }
        } else {
            PushRegistration.disable()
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

    /// First 8 bytes of the pinned key fingerprint, in hex groups.
    static func fingerprint(_ data: Data) -> String {
        data.prefix(8).map { String(format: "%02X", $0) }.joined(separator: ":")
    }
}
