import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.dismiss) private var dismiss
    @State private var pushOn = PushRegistration.enabled
    @State private var forgetting: HostClient?
    @State private var pairing = false

    var body: some View {
        NavigationStack {
            Form {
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
                    Label("Web links", systemImage: "safari")
                    Text("http and https links open with the system browser, so Universal Links open their app. Copy or Open in Safari from a link prompt.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Text("Local addresses (localhost, 127.0.0.1, ::1, 0.0.0.0) never open Safari on this iPhone.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    if links.preferences.trustedSchemes.isEmpty {
                        Text("No trusted link schemes. Other apps ask before they open.")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(links.preferences.trustedSchemes.sorted(), id: \.self) { scheme in
                            HStack {
                                Text("\(scheme)://")
                                    .font(.system(.footnote, design: .monospaced))
                                Spacer()
                                Button("Remove") { links.untrust(scheme) }
                                    .buttonStyle(.borderless)
                            }
                        }
                    }
                } header: {
                    Text("Links")
                } footer: {
                    Text("Trusted link schemes open without a question. Links never allow or deny a permission from the iPhone.")
                }
                Section {
                    Label("Face ID protects the key of this iPhone", systemImage: "faceid")
                    Text("The app asks for Face ID once each time it opens, and again for each terminal or chat you open. If you change Face ID, pair again.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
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
