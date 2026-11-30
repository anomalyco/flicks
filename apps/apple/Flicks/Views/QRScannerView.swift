import AVFoundation
import SwiftUI
import VisionKit

/// Scans a pairing QR code: VisionKit's live scanner where the device supports it, otherwise an
/// AVFoundation metadata scanner, otherwise a note (the simulator has no camera).
struct QRScannerView: View {
    var found: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if DataScannerViewController.isSupported, DataScannerViewController.isAvailable {
                    DataScanner(found: found)
                } else if AVCaptureDevice.default(for: .video) != nil {
                    CameraScanner(found: found)
                } else {
                    ContentUnavailableView("No camera", systemImage: "camera", description: Text("Paste the pairing link instead."))
                }
            }
            .ignoresSafeArea()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
            }
        }
    }
}

private struct DataScanner: UIViewControllerRepresentable {
    var found: (String) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])], qualityLevel: .balanced, isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(found: found) }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        let found: (String) -> Void
        var done = false
        init(found: @escaping (String) -> Void) { self.found = found }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for item in items {
                if case let .barcode(code) = item, let text = code.payloadStringValue, text.hasPrefix("flicks://pair?"), !done {
                    done = true
                    scanner.stopScanning()
                    found(text)
                }
            }
        }
    }
}

private struct CameraScanner: UIViewControllerRepresentable {
    var found: (String) -> Void

    func makeUIViewController(context: Context) -> CameraController {
        let controller = CameraController()
        controller.found = found
        return controller
    }

    func updateUIViewController(_ controller: CameraController, context: Context) {}
}

final class CameraController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var found: ((String) -> Void)?
    private let session = AVCaptureSession()
    private var done = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        guard let device = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: device),
              session.canAddInput(input) else { return }
        session.addInput(input)
        let output = AVCaptureMetadataOutput()
        guard session.canAddOutput(output) else { return }
        session.addOutput(output)
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]
        let preview = AVCaptureVideoPreviewLayer(session: session)
        preview.videoGravity = .resizeAspectFill
        preview.frame = view.bounds
        view.layer.addSublayer(preview)
        let box = SessionBox(session: session)
        DispatchQueue.global(qos: .userInitiated).async { box.session.startRunning() }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        view.layer.sublayers?.first?.frame = view.bounds
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        let box = SessionBox(session: session)
        DispatchQueue.global(qos: .userInitiated).async { box.session.stopRunning() }
    }

    nonisolated func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
        let text = objects.compactMap { ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }.first { $0.hasPrefix("flicks://pair?") }
        guard let text else { return }
        MainActor.assumeIsolated {
            guard !done else { return }
            done = true
            found?(text)
        }
    }
}

/// AVCaptureSession is thread-safe to start and stop off the main thread, as Apple recommends.
private nonisolated struct SessionBox: @unchecked Sendable {
    let session: AVCaptureSession
}
