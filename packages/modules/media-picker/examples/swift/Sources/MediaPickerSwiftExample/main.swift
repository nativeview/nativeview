import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMediaPickerApple

private final class ExampleMediaPickerProvider: MediaPickerProvider, @unchecked Sendable {
    func capabilities(surface _: NvSurfaceToken) throws -> MediaPickerCapabilities {
        MediaPickerCapabilities(supportsPhotoPicker: true, supportsMultiSelect: true, supportsOrderedSelection: true)
    }

    func pickMedia(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts _: MediaPickerOptions,
        completion: @escaping @Sendable (Result<[PickedMedia], DirectError>) -> Void
    ) {
        completion(.success([
            PickedMedia(
                assetId: "photo-1",
                uriOrPath: "file:///tmp/photo-1.jpg",
                mimeType: "image/jpeg",
                kind: .image,
                width: 1600,
                height: 1200
            ),
        ]))
    }

    func captureMedia(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts _: SystemCaptureOptions,
        completion: @escaping @Sendable (Result<PickedMedia?, DirectError>) -> Void
    ) {
        completion(.success(nil))
    }

    func openEmbedded(surface _: NvSurfaceToken, opts _: EmbeddedPickerOptions) throws -> UInt32 { 1 }
    func updateEmbedded(surface _: NvSurfaceToken, pickerId _: UInt32, opts _: EmbeddedPickerOptions) throws {}
    func deselectItems(surface _: NvSurfaceToken, pickerId _: UInt32, assetIds _: [String]) throws {}
    func closeEmbedded(surface _: NvSurfaceToken, pickerId _: UInt32) throws {}
}

@main
struct MediaPickerSwiftExample {
    static func main() async throws {
        NvServiceRegistry.shared.registerProvider(
            ExampleMediaPickerProvider(),
            for: MediaPickerDirectConstants.serviceId
        )

        // #region quickstart
        let picker = MediaPickerClient()
        let caps = try picker.capabilities()

        var picked: [PickedMedia] = []
        if caps.supportsPhotoPicker {
            picked = try await picker.pickMedia(
                MediaPickerOptions(filter: .images, maxSelection: 5, orderedSelection: true)
            )
        }
        // #endregion quickstart

        precondition(picked.count == 1 && picked[0].assetId == "photo-1")
        print("Swift MediaPickerClient example passed: count=\(picked.count)")
    }
}
