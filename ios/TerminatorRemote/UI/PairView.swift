import SwiftUI

/// Scan or paste the QR link from Settings → Notifications → Phone on the computer.
struct PairView: View {
    @EnvironmentObject private var client: HostsModel
    @Environment(\.dismiss) private var dismiss
    @State private var scanning = false
    @State private var pasted = ""
    @State private var deviceName = "iPhone"
    @State private var linkError: String?

    var body: some View {
        NavigationStack {
            Form {
                if let progress = client.pairingProgress {
                    progressSection(progress)
                } else {
                    startSection
                }
            }
            .navigationTitle("Pair")
            .sheet(isPresented: $scanning) { scannerSheet }
            .onAppear(perform: takeOpenedLink)
            .onChange(of: client.openedLink) { _, _ in takeOpenedLink() }
            // Shown as a sheet for another computer: close when it is paired.
            .onChange(of: client.hosts.count) { old, new in if new > old, old > 0 { dismiss() } }
        }
    }

    private func takeOpenedLink() {
        guard let link = client.openedLink else { return }
        client.openedLink = nil
        client.startPairing(link, deviceName: deviceName)
    }

    private var startSection: some View {
        Group {
            Section {
                Text("On the computer, open Settings → Notifications → iPhone app and click Pair iPhone.")
                Button("Scan QR code") { scanning = true }
                    .disabled(!QRScannerView.isAvailable)
                if !QRScannerView.isAvailable {
                    Text("The camera scanner is not available. Paste the link below.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            Section("Or paste the link") {
                TextField("terminator://pair?…", text: $pasted, axis: .vertical)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .font(.system(.footnote, design: .monospaced))
                Button("Pair") { use(pasted) }
                    .disabled(pasted.isEmpty)
                if let linkError {
                    Text(linkError).foregroundStyle(.red)
                }
            }
            Section("Name on the computer") {
                TextField("iPhone", text: $deviceName)
            }
        }
    }

    @ViewBuilder
    private func progressSection(_ progress: PairingProgress) -> some View {
        Section {
            switch progress {
            case .connecting:
                HStack {
                    ProgressView()
                    Text("Connecting to the computer…")
                }
            case let .confirm(code):
                VStack(spacing: 12) {
                    Text("\(code.prefix(3)) \(code.suffix(3))")
                        .font(.system(size: 44, weight: .semibold, design: .monospaced))
                        .accessibilityLabel(code.map(String.init).joined(separator: " "))
                    Text("Enter this code on your computer")
                        .font(.headline)
                    Text("Type it in Terminator to approve this iPhone.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical)
            case let .failed(message):
                Text(message).foregroundStyle(.red)
            }
            Button(progress.isFailure ? "Try again" : "Cancel", role: progress.isFailure ? nil : .cancel) {
                client.cancelPairing()
            }
        }
    }

    private var scannerSheet: some View {
        NavigationStack {
            QRScannerView { text in
                scanning = false
                use(text)
            }
            .ignoresSafeArea()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { scanning = false }
                }
            }
        }
    }

    private func use(_ text: String) {
        do {
            let link = try PairingLink(parsing: text)
            linkError = nil
            client.startPairing(link, deviceName: deviceName)
        } catch {
            linkError = "This is not a Terminator pairing link."
        }
    }
}

private extension PairingProgress {
    var isFailure: Bool {
        if case .failed = self { return true }
        return false
    }
}
