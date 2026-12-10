import CNvAbi
import NativeViewSplashAppleCore
import NativeViewHost
import NativeViewHostAbi

/// Apple Direct-FFI `splash` leaf implementing the generated `HybridSplashHost` (`nv codegen abi`).
public final class AppleSplashHost: HybridSplashHost {
    public init() {}

    public func preventAutoHide(surface _: NvSurfaceToken) throws {
        _ = nv_splash_apple_is_supported()
    }

    public func hide(surface _: NvSurfaceToken, exit _: SplashExit) throws {}

    public func state(surface _: NvSurfaceToken) throws -> SplashState {
        .hidden
    }

    public func metrics(surface _: NvSurfaceToken) throws -> SplashMetrics {
        SplashMetrics()
    }
}
