import AVFoundation
import SwiftUI
import UIKit
import VisionKit

/// Camera QR scanner. Calls `onScan` once with the first QR payload (the
/// caller validates the pairing link), or `onFailure` when the camera is off
/// or does not start.
struct QRScannerView: UIViewControllerRepresentable {
    let onScan: (String) -> Void
    var onFailure: ((String) -> Void)? = nil

    init(onScan: @escaping (String) -> Void, onFailure: ((String) -> Void)? = nil) {
        self.onScan = onScan
        self.onFailure = onFailure
    }

    static var isAvailable: Bool {
        DataScannerViewController.isSupported && DataScannerViewController.isAvailable
    }

    func makeUIViewController(context: Context) -> ScannerHostController {
        let controller = ScannerHostController(delegate: context.coordinator)
        controller.onFailure = onFailure
        return controller
    }

    func updateUIViewController(_ controller: ScannerHostController, context: Context) {
        controller.onFailure = onFailure
        controller.startIfNeeded()
    }

    static func dismantleUIViewController(_ controller: ScannerHostController, coordinator: Coordinator) {
        controller.stop()
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(onScan: onScan)
    }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let onScan: (String) -> Void
        private var done = false

        init(onScan: @escaping (String) -> Void) {
            self.onScan = onScan
        }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            // Report the first QR code whatever it holds, so a wrong code
            // (for example the Phone page code) gets a clear message
            // instead of the scanner silently doing nothing.
            for item in items {
                guard !done, case let .barcode(code) = item, let text = code.payloadStringValue
                else { continue }
                done = true
                scanner.stopScanning()
                onScan(text)
            }
        }
    }
}

/// Hosts the scanner so scanning starts only after the controller is on screen.
final class ScannerHostController: UIViewController {
    private let scanner: DataScannerViewController
    private var retry: DispatchWorkItem?
    private var attempts = 0
    private var reported = false
    var onFailure: ((String) -> Void)?

    init(delegate: DataScannerViewControllerDelegate) {
        scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            recognizesMultipleItems: false,
            isHighFrameRateTrackingEnabled: false,
            isHighlightingEnabled: true
        )
        super.init(nibName: nil, bundle: nil)
        scanner.delegate = delegate
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        addChild(scanner)
        scanner.view.frame = view.bounds
        scanner.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(scanner.view)
        scanner.didMove(toParent: self)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        attempts = 0
        startIfNeeded()
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        stop()
    }

    func startIfNeeded() {
        guard viewIfLoaded?.window != nil, !scanner.isScanning else { return }
        if !DataScannerViewController.isSupported {
            report("This iPhone cannot scan QR codes. Paste the pairing link instead.")
            return
        }
        if let message = cameraMessage() {
            report(message)
            return
        }
        do {
            try scanner.startScanning()
            retry?.cancel()
            retry = nil
        } catch {
            // The camera may still be starting or permission may be pending:
            // retry a few times while the view is on screen.
            guard attempts < 25 else {
                report("The camera did not start. Check camera access in Settings.")
                return
            }
            attempts += 1
            retry?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.startIfNeeded() }
            retry = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: work)
        }
    }

    /// A plain message when camera access is off or restricted.
    private func cameraMessage() -> String? {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .denied, .restricted:
            return "Camera access is off. Turn on Camera for Terminator Remote in Settings."
        case .notDetermined:
            return nil
        case .authorized:
            return nil
        @unknown default:
            return nil
        }
    }

    private func report(_ message: String) {
        guard !reported else { return }
        reported = true
        retry?.cancel()
        retry = nil
        DispatchQueue.main.async { [weak self] in
            self?.onFailure?(message)
        }
    }

    func stop() {
        retry?.cancel()
        retry = nil
        scanner.stopScanning()
    }

    deinit {
        retry?.cancel()
    }
}
