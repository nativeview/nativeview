import Foundation
import NativeViewHostAbi

// MARK: - Host-Written Scene Surfaces

extension NvSurfaceController {
    /// A surface showing `scene`, a scene the host writes itself, served in process by
    /// `SceneRuntime` instead of `libnv_runtime` (no app attached), under `surfaceId` (a fresh id
    /// when `nil`).
    public convenience init(
        scene: SceneSurface,
        surfaceId: UInt32? = nil,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry()
    ) throws {
        // Unregistered by the session's `destroy`, also when `init` throws after creating it.
        let id = SceneRuntime.shared.register(scene, surfaceId: surfaceId)
        try self.init(surfaceId: id, getInterface: nvNoAppInterface, runtimeApi: SceneRuntime.api, components: components)
    }
}
