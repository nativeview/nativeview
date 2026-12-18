import CNvAbi
import Foundation
import NativeViewHost
import NativeViewShareApple

private final class ExampleShareProvider: ShareProvider, @unchecked Sendable {
    func canShare(surface _: NvSurfaceToken) throws -> Bool { true }
    func share(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        payload _: SharePayload,
        completion: @escaping @Sendable (Result<ShareResult, DirectError>) -> Void
    ) {
        completion(.success(ShareResult(outcome: .completed, activityType: "example.share")))
    }
}

@main
struct ShareSwiftExample {
    static func main() async throws {
        NvServiceRegistry.shared.registerProvider(ExampleShareProvider(), for: ShareDirectConstants.serviceId)

        // #region quickstart
        let share = ShareClient()

        let available = try share.canShare()
        let result = try await share.share(SharePayload(
            title: "NativeView Docs",
            text: "Cross-platform native UI",
            url: "https://nativeview.dev/docs",
            filePaths: [],
            subject: "NativeView"
        ))
        // #endregion quickstart

        precondition(available)
        precondition(result.outcome == .completed)
        print("Swift ShareClient example passed: \(result.activityType ?? "")")
    }
}
