import SwiftUI
import UIKit

/// Scan or paste the QR link from Settings → Notifications → iPhone app on the computer.
struct PairView: View {
    @EnvironmentObject private var client: HostsModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isPresented) private var isPresented
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var scanning = false
    @State private var pasted = ""
    @State private var pastedExpanded = false
    @State private var deviceName = "iPhone"
    @State private var linkError: String?
    /// A scanned QR code that is not a pairing link. Shown above Scan,
    /// because the paste section may be collapsed.
    @State private var scanError: String?
    /// An external or pasted link waits here until the user checks the
    /// relay host, room and fingerprint and taps Pair explicitly.
    @State private var pendingLink: PairingLink?
    /// The name step after pairing.
    @State private var computerName = ""

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Spacing.large) {
                    if let progress = client.pairingProgress {
                        progressSection(progress)
                    } else if let link = pendingLink {
                        pendingSection(link)
                    } else {
                        startSections
                    }
                }
                .padding(Theme.Spacing.large)
            }
            .background(Theme.groupedBackground)
            .navigationTitle("Pair")
            .sheet(isPresented: $scanning) { scannerSheet }
            .onAppear(perform: takeOpenedLink)
            .onChange(of: client.openedLink) { _, _ in takeOpenedLink() }
            // Shown as a sheet for another computer: close when it is named.
            .onChange(of: client.pairingProgress) { old, new in
                if case .name = old, new == nil, isPresented { dismiss() }
            }
            // Closed by a swipe: the computer keeps its default name.
            .onDisappear { client.finishNaming(nil) }
        }
    }

    private func takeOpenedLink() {
        guard let link = client.openedLink else { return }
        client.openedLink = nil
        pendingLink = link
    }

    private func pendingSection(_ link: PairingLink) -> some View {
        VStack(alignment: .leading, spacing: Theme.Spacing.medium) {
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Label("Check this computer", systemImage: "link.badge.plus")
                        .font(.headline)
                        .foregroundStyle(Theme.textPrimary)
                    Text("A pairing link can pair this iPhone with the computer shown below. Check every value before you continue.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                    DetailRow(label: "Relay", value: link.relayURL.host() ?? link.relayURL.absoluteString)
                    DetailRow(label: "Room", value: link.roomId)
                    DetailRow(label: "Fingerprint", value: PairingLink.fingerprintText(link.daemonFingerprint))
                }
            }
            Button {
                let link = link
                pendingLink = nil
                client.startPairing(link, deviceName: deviceName)
            } label: {
                Label("Pair with this computer", systemImage: "checkmark.shield")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(PrimaryButtonStyle(fullWidth: true))
            .accessibilityHint("Starts pairing after Face ID with the shown relay, room and fingerprint.")
            Button("Cancel") {
                pendingLink = nil
            }
            .buttonStyle(SecondaryButtonStyle(fullWidth: true))
        }
    }

    private var startSections: some View {
        VStack(alignment: .leading, spacing: Theme.Spacing.large) {
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    Label("Pair this iPhone", systemImage: "qrcode.viewfinder")
                        .font(.headline)
                        .foregroundStyle(Theme.textPrimary)
                    Text("On the computer, open Settings → Notifications → iPhone app and click Pair iPhone.")
                        .font(.subheadline)
                        .foregroundStyle(Theme.textSecondary)
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                if let scanError {
                    InlineBanner(
                        text: scanError,
                        icon: "exclamationmark.triangle.fill",
                        tone: .danger,
                        dismiss: { self.scanError = nil }
                    )
                }
                if QRScannerView.isAvailable {
                    Button {
                        scanError = nil
                        scanning = true
                    } label: {
                        Label(scanError == nil ? "Scan QR code" : "Scan again", systemImage: "qrcode.viewfinder")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PrimaryButtonStyle(fullWidth: true))
                    .accessibilityHint("Opens the camera to scan the pairing QR code.")
                } else {
                    InlineBanner(
                        text: "The camera scanner is not available. Paste the pairing link below.",
                        icon: "camera.fill",
                        tone: .warning
                    )
                }
                Text("Open Settings → Notifications → iPhone app → Pair iPhone for this QR code. Hold the phone so it is inside the frame.")
                    .font(.footnote)
                    .foregroundStyle(Theme.textSecondary)
            }

            pasteSection

            Card(padding: 12) {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Name on the computer")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(Theme.textSecondary)
                    TextField("iPhone", text: $deviceName)
                        .textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Name on the computer")
                    Text("The computer shows this name when you approve the iPhone.")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                }
            }

            Card(padding: 12) {
                VStack(alignment: .leading, spacing: 8) {
                    Label("Face check and approval", systemImage: "faceid")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                    Text("Face ID protects the key of this iPhone. After scanning, type the six-digit code in Terminator on the computer and click Approve iPhone. The code matches this iPhone and that computer.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                    Text("If the code is not shown, or the computer does not ask for it, cancel and start pairing again.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            .accessibilityElement(children: .combine)
        }
    }

    private var pasteSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button {
                let animation = Theme.animation(reduceMotion)
                if reduceMotion {
                    pastedExpanded.toggle()
                } else {
                    withAnimation(animation) { pastedExpanded.toggle() }
                }
            } label: {
                HStack {
                    Label("Paste pairing link", systemImage: "doc.on.clipboard")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Image(systemName: pastedExpanded ? "chevron.up" : "chevron.down")
                        .font(.caption.weight(.semibold))
                }
                .frame(minHeight: Theme.tapTarget)
                .contentShape(Rectangle())
            }
            .buttonStyle(PressableButtonStyle())
            .foregroundStyle(Theme.accent)
            .accessibilityHint(pastedExpanded ? "Hides the link field." : "Shows the link field.")
            if pastedExpanded {
                VStack(alignment: .leading, spacing: 8) {
                    TextField("terminator://pair?…", text: $pasted, axis: .vertical)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .font(.system(.footnote, design: .monospaced))
                        .textFieldStyle(.roundedBorder)
                        .lineLimit(2...5)
                        .accessibilityLabel("Pairing link")
                    if let linkError {
                        InlineBanner(
                            text: linkError,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            dismiss: { self.linkError = nil }
                        )
                    }
                    Button("Pair with link") { use(pasted) }
                        .buttonStyle(SecondaryButtonStyle(fullWidth: true))
                        .disabled(pasted.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .padding(12)
                .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
                        .strokeBorder(Theme.cardBorder, lineWidth: 1)
                )
            }
        }
    }

    @ViewBuilder
    private func progressSection(_ progress: PairingProgress) -> some View {
        switch progress {
        case .connecting:
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Connecting to the computer…")
                            .font(.headline)
                            .foregroundStyle(Theme.textPrimary)
                    }
                    Text("Keep the QR code visible on the computer until this step ends.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                    Button("Cancel") { client.cancelPairing() }
                        .buttonStyle(SecondaryButtonStyle(fullWidth: true))
                }
            }
            // Keep the Cancel button as its own VoiceOver element.
            .accessibilityElement(children: .contain)
        case let .confirm(code):
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    Label("Enter this code on your computer", systemImage: "number")
                        .font(.headline)
                        .foregroundStyle(Theme.textPrimary)
                    ViewThatFits(in: .horizontal) {
                        pairingCode(code, style: .largeTitle)
                        pairingCode(code, style: .title)
                        pairingCode(code, style: .headline)
                    }
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.vertical, 12)
                    .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(code.map(String.init).joined(separator: " "))
                    .accessibilityHint("Six-digit code. Type it on the computer.")
                    Text("Type it in Terminator on the computer, then click Approve iPhone. The Face ID check already matched this iPhone's key.")
                        .font(.subheadline)
                        .foregroundStyle(Theme.textSecondary)
                    Text("Only click Approve if this code matches the one on the computer. If it does not match, cancel and start again.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            Button("Cancel pairing") { client.cancelPairing() }
                .buttonStyle(SecondaryButtonStyle(fullWidth: true))
        case let .name(roomId):
            namingSection(client.host(roomId))
        case let .failed(message):
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    InlineBanner(
                        text: message,
                        icon: "exclamationmark.triangle.fill",
                        tone: .danger
                    )
                    Text("Nothing was paired. Check the computer and try again.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            Button("Try again") { client.cancelPairing() }
                .buttonStyle(PrimaryButtonStyle(fullWidth: true))
        }
    }

    private func namingSection(_ host: HostClient?) -> some View {
        VStack(alignment: .leading, spacing: Theme.Spacing.medium) {
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Label("Paired", systemImage: "checkmark.circle.fill")
                        .font(.headline)
                        .foregroundStyle(Theme.success)
                    Text("Name this computer")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(Theme.textSecondary)
                    TextField(host?.pairing.computerName ?? "Computer", text: $computerName)
                        .textFieldStyle(.roundedBorder)
                        .submitLabel(.done)
                        .onSubmit { client.finishNaming(computerName) }
                        .accessibilityLabel("Computer name")
                    Text("Alerts and permission requests show this name. It stays on this iPhone.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            Button("Save") { client.finishNaming(computerName) }
                .buttonStyle(PrimaryButtonStyle(fullWidth: true))
                .disabled(ComputerName.clean(computerName) == nil)
            Button("Not now") { client.finishNaming(nil) }
                .buttonStyle(SecondaryButtonStyle(fullWidth: true))
        }
        .onAppear {
            computerName = host?.customName ?? ""
            Announce.say("Paired. Name this computer.")
        }
    }

    private func pairingCode(_ code: String, style: Font.TextStyle) -> some View {
        Text("\(code.prefix(3)) \(code.suffix(3))")
            .font(.system(style, design: .monospaced, weight: .semibold))
            .foregroundStyle(Theme.textPrimary)
            .lineLimit(1)
            .textSelection(.enabled)
            .padding(.horizontal, 4)
    }

    private var scannerSheet: some View {
        ScannerSheet(
            onScan: { text in
                scanning = false
                use(text, scanned: true)
            },
            onCancel: { scanning = false }
        )
    }

    private func use(_ text: String, scanned: Bool = false) {
        do {
            let link = try PairingLink(parsing: text)
            linkError = nil
            scanError = nil
            pendingLink = link
        } catch {
            let notPairingLink = (error as? PairingLink.Failure) == .notPairingLink
            if scanned {
                let message = notPairingLink
                    ? "That QR code is not a Terminator pairing link. Use Settings → Notifications → iPhone app → Pair iPhone on the computer."
                    : "That QR code is a Terminator pairing link, but it is incomplete or invalid. Copy a new link from Settings → Notifications → iPhone app → Pair iPhone."
                scanError = message
                // Wait for the scanner sheet to close so VoiceOver reads it.
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 600_000_000)
                    Announce.say(message)
                }
            } else {
                linkError = notPairingLink
                    ? "This is not a Terminator pairing link."
                    : "This pairing link is incomplete or invalid."
                Announce.say(linkError ?? "")
            }
        }
    }
}

/// Full-screen scanner with a frame, guidance, and a camera error with Open Settings.
private struct ScannerSheet: View {
    let onScan: (String) -> Void
    let onCancel: () -> Void
    @State private var cameraError: String?

    var body: some View {
        NavigationStack {
            ZStack {
                Color.black.ignoresSafeArea()
                if let cameraError {
                    VStack(spacing: Theme.Spacing.medium) {
                        ErrorStateView(
                            title: "Camera is not available",
                            message: cameraError,
                            retryTitle: nil,
                            retry: nil,
                            secondaryTitle: "Open Settings",
                            secondary: { PushRegistration.openSystemSettings() }
                        )
                        Button("Cancel") { onCancel() }
                            .buttonStyle(SecondaryButtonStyle())
                            .padding(.bottom, Theme.Spacing.large)
                    }
                } else {
                    QRScannerView(
                        onScan: onScan,
                        onFailure: { message in cameraError = message }
                    )
                    .ignoresSafeArea()
                    ScannerFrameOverlay()
                }
            }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { onCancel() }
                        .frame(minHeight: Theme.tapTarget)
                }
            }
            .toolbarColorScheme(.dark, for: .navigationBar)
            .navigationTitle("Scan QR code")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}

/// The scanner frame and plain guidance text.
private struct ScannerFrameOverlay: View {
    var body: some View {
        VStack(spacing: Theme.Spacing.large) {
            Spacer()
            ZStack {
                RoundedRectangle(cornerRadius: 20, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.95), lineWidth: 3)
                    .frame(width: 250, height: 250)
                Image(systemName: "qrcode.viewfinder")
                    .font(.system(size: 44, weight: .light))
                    .foregroundStyle(Color.white.opacity(0.7))
                    .accessibilityHidden(true)
            }
            .accessibilityHidden(true)
            Text("Hold the pairing QR code inside the frame")
                .font(.headline)
                .foregroundStyle(Color.white)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(Color.black.opacity(0.6), in: Capsule())
                .padding(.horizontal, 24)
            Spacer()
        }
        .allowsHitTesting(false)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Hold the pairing QR code inside the frame.")
    }
}
