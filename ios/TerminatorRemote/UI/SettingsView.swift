import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var client: RemoteClient
    @Environment(\.dismiss) private var dismiss
    @State private var pushOn = PushRegistration.enabled
    @State private var confirmForget = false

    var body: some View {
        NavigationStack {
            Form {
                if let pairing = client.pairing {
                    Section("Paired computer") {
                        LabeledContent("Relay", value: pairing.relayURL.host() ?? pairing.relayURL.absoluteString)
                        LabeledContent("Room", value: pairing.roomId)
                        LabeledContent("Key", value: Self.fingerprint(pairing.daemonFingerprint))
                        LabeledContent("This iPhone", value: pairing.deviceName)
                        LabeledContent("Paired", value: pairing.pairedAt.formatted(date: .abbreviated, time: .shortened))
                    }
                }
                Section {
                    Toggle("Notifications", isOn: $pushOn)
                        .onChange(of: pushOn) { _, on in setPush(on) }
                } footer: {
                    Text("Alerts are encrypted on the computer. Notice text shows only if you allow it there.")
                }
                Section {
                    Label("Face ID protects the key of this iPhone", systemImage: "faceid")
                    Text("The app asks for Face ID once each time it opens. If you change Face ID, pair again.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                Section {
                    Button("Forget pairing", role: .destructive) { confirmForget = true }
                } footer: {
                    Text("Also remove this iPhone on the computer.")
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .confirmationDialog("Forget this computer?", isPresented: $confirmForget, titleVisibility: .visible) {
                Button("Forget pairing", role: .destructive) {
                    if pushOn { PushRegistration.disable() }
                    client.forget()
                    dismiss()
                }
            }
        }
    }

    private func setPush(_ on: Bool) {
        if on {
            Task { if !(await PushRegistration.enable()) { pushOn = false } }
        } else {
            PushRegistration.disable()
        }
    }

    /// First 8 bytes of the pinned key fingerprint, in hex groups.
    static func fingerprint(_ data: Data) -> String {
        data.prefix(8).map { String(format: "%02X", $0) }.joined(separator: ":")
    }
}
