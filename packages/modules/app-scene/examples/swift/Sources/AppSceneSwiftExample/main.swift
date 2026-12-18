import CNvAbi
import Foundation
import NativeViewAppSceneApple
import NativeViewHost

@main
enum AppSceneSwiftExample {
    static func main() throws {
        let host = NvAppSceneAppleHost()
        defer {
            NvServiceRegistry.shared.clear()
            host.shutdown()
        }
        NvServiceRegistry.shared.registerProvider(host, for: AppSceneDirectConstants.serviceId)

        // #region quickstart
        let scene = AppSceneClient()

        let caps = try scene.capabilities()
        guard caps.supportsMultiSurface else { return }

        let spec = SurfaceOpenSpec(
            surfaceKey: "settings",
            singleton: true,
            role: .secondary,
            title: "Settings",
            initialProps: [],
            initialBounds: ScreenRect(x: 120, y: 80, width: 640, height: 480),
            minSize: nil,
            maxSize: nil,
            flags: 0x3,
            parentSurfaceId: 0,
            anchorKind: .none,
            anchorId: 0,
            anchorRect: nil,
            preferredEdge: .auto,
            chrome: .floatingPanel,
            sizing: .fixed,
            dismiss: .manual,
            material: .opaque,
            hibernateOnDismiss: false,
            followActiveSpace: false
        )
        let sid = try scene.openSurface(spec)
        try scene.setSurfaceTitle(surfaceId: sid, title: "Preferences")
        try scene.closeSurface(surfaceId: sid, force: true)
        // #endregion quickstart

        precondition(sid > 0)
        print("Swift AppSceneClient example passed: sid=\(sid)")
    }
}
