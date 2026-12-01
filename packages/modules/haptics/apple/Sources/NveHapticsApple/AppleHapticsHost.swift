import CNveAbi
import NveHapticsAppleCore
import NveHost

/// Native Apple Direct-FFI haptics leaf delegating to the canonical `NveHapticsAppleCore` C/ObjC core.
public final class AppleHapticsHost: HybridHapticsHost, @unchecked Sendable {
    public init() {}

    public func impact(surface _: NveSurfaceToken, style: ImpactStyle) throws {
        let rc = nve_haptics_apple_impact(style.rawValue)
        if rc != NVE_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func notification(surface _: NveSurfaceToken, kind: NotificationHaptic) throws {
        let rc = nve_haptics_apple_notification(kind.rawValue)
        if rc != NVE_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func selection(surface _: NveSurfaceToken) throws {
        let rc = nve_haptics_apple_selection()
        if rc != NVE_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }
}
