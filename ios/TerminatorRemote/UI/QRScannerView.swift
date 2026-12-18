import SwiftUI
import UIKit
import VisionKit

/// Camera QR scanner. Calls `onScan` once with the first `terminator://pair` payload.
struct QRScannerView: UIViewControllerRepresentable {
    let onScan: (String) -> Void

    static var isAvailable: Bool {
        DataScannerViewController.isSupported && DataScannerViewController.isAvailable
    }

    func makeUIViewController(context: Context) -> ScannerHostController {
        ScannerHostController(delegate: context.coordinator)
    }

    func updateUIViewController(_ controller: ScannerHostController, context: Context) {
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
            for item in items {
                guard !done, case let .barcode(code) = item, let text = code.payloadStringValue,
                      text.lowercased().hasPrefix("terminator://pair") else { continue }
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
        do {
            try scanner.startScanning()
            retry?.cancel()
            retry = nil
        } catch {
            // The camera may still be starting or permission may be pending:
            // retry a few times while the view is on screen.
            guard attempts < 25 else { return }
            attempts += 1
            retry?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.startIfNeeded() }
            retry = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: work)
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
