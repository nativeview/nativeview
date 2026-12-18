import CNvAbi
import Foundation
import NativeViewHost
import NativeViewLinkingApple

private final class ExampleLinkingProvider: LinkingProvider, @unchecked Sendable {
    struct State {
        var opened: [String] = []
        var pending: [String] = ["nvdemo://welcome"]
    }
    let state = NvLockedState(State())

    func openUrl(surface _: NvSurfaceToken, url: String) throws {
        state.withLock { $0.opened.append(url) }
    }
    func canOpenUrl(surface _: NvSurfaceToken, url: String) throws -> Bool {
        url.hasPrefix("https://") || url.hasPrefix("nvdemo://")
    }
    func takePendingUrl(surface _: NvSurfaceToken) throws -> String? {
        state.withLock { $0.pending.isEmpty ? nil : $0.pending.removeFirst() }
    }
    func isAppClip(surface _: NvSurfaceToken) throws -> Bool { false }
    func presentAppClipOverlay(surface _: NvSurfaceToken, position _: AppClipOverlayPosition) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
    func dismissAppClipOverlay(surface _: NvSurfaceToken) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
}

@main
struct LinkingSwiftExample {
    static func main() throws {
        let provider = ExampleLinkingProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: LinkingDirectConstants.serviceId)

        // #region quickstart
        let linking = LinkingClient()

        let canOpen = try linking.canOpenUrl("https://nativeview.dev/docs")
        try linking.openUrl("https://nativeview.dev/docs")
        let pending = try linking.takePendingUrl()
        // #endregion quickstart

        precondition(canOpen, "expected https:// to be supported")
        precondition(pending == "nvdemo://welcome", "expected queued launch URL")
        precondition(provider.state.withLock { $0.opened } == ["https://nativeview.dev/docs"])
        print("Swift LinkingClient example passed: \(pending ?? "")")
    }
}
