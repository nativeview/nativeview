import CNvAbi
import NativeViewHapticsAppleCore
import NativeViewHost

/// Native Apple Direct-FFI haptics leaf delegating to the canonical `NativeViewHapticsAppleCore` C/ObjC core.
public final class AppleHapticsHost: HapticsProvider, Sendable {
    public init() {}

    public func impact(surface _: NvSurfaceToken, style: ImpactStyle) throws {
        let rc = nv_haptics_apple_impact(style.rawValue)
        if rc != NV_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func notification(surface _: NvSurfaceToken, kind: NotificationHaptic) throws {
        let rc = nv_haptics_apple_notification(kind.rawValue)
        if rc != NV_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func selection(surface _: NvSurfaceToken) throws {
        let rc = nv_haptics_apple_selection()
        if rc != NV_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func interaction(surface _: NvSurfaceToken, kind: InteractionHaptic) throws {
        let rc = nv_haptics_apple_interaction(kind.rawValue)
        if rc != NV_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func prepare(surface _: NvSurfaceToken, style: HapticStyle) throws {
        let rc = nv_haptics_apple_prepare(style.rawValue)
        if rc != NV_HAPTICS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }
}

private let _nvRegisterHapticsOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: HapticsDirectConstants.serviceId) {
        AppleHapticsHost()
    }
}()

@inline(__always)
internal func _nvEnsureHapticsRegistered() {
    _ = _nvRegisterHapticsOnce
}
