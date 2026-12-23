import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSplashAppleCore
import SplashHybridAbi

/// Configuration for creating an isolated `AppleSplashHost` instance (typically for tests or
/// custom embedding).
public struct SplashAppleConfig: Sendable, Equatable {
    /// Default splash exit animation duration in milliseconds from `nv_splash_policy.generated.h`.
    public static var defaultExitDurationMs: UInt32 { nv_splash_apple_default_exit_duration_ms() }

    public var backgroundHex: String?
    public var darkBackgroundHex: String?
    public var imageName: String?
    public var darkImageName: String?
    public var imageWidthPt: UInt32
    public var holdManual: Bool
    public var hasSplash: Bool

    public init(
        backgroundHex: String? = "#FFFFFF",
        darkBackgroundHex: String? = nil,
        imageName: String? = nil,
        darkImageName: String? = nil,
        imageWidthPt: UInt32 = nv_splash_apple_default_image_width_pt(),
        holdManual: Bool = false,
        hasSplash: Bool = true
    ) {
        self.backgroundHex = backgroundHex
        self.darkBackgroundHex = darkBackgroundHex
        self.imageName = imageName
        self.darkImageName = darkImageName
        self.imageWidthPt = imageWidthPt
        self.holdManual = holdManual
        self.hasSplash = hasSplash
    }
}

/// Apple (iOS UIKit + macOS AppKit) Swift 6 Direct-FFI `splash` leaf implementing the generated
/// `SplashProvider` over `NativeViewSplashAppleCore`.
public final class AppleSplashHost: SplashProvider, @unchecked Sendable {
    private let handle: OpaquePointer
    private let ownsHandle: Bool

    /// Creates a host backed by the process-wide shared splash controller (`Bundle.main.infoDictionary`).
    public init() {
        guard let shared = nv_splash_apple_shared() else {
            preconditionFailure("nv_splash_apple_shared returned null")
        }
        self.handle = shared
        self.ownsHandle = false
    }

    /// Creates an isolated host backed by explicit `config`.
    public init(config: SplashAppleConfig) {
        let created: OpaquePointer? = Self.withCString(config.backgroundHex) { bgPtr in
            Self.withCString(config.darkBackgroundHex) { darkBgPtr in
                Self.withCString(config.imageName) { imgPtr in
                    Self.withCString(config.darkImageName) { darkImgPtr in
                        var raw = NvSplashAppleConfig(
                            background_hex: bgPtr,
                            dark_background_hex: darkBgPtr,
                            image_name: imgPtr,
                            dark_image_name: darkImgPtr,
                            image_width_pt: config.imageWidthPt,
                            hold_manual: config.holdManual ? 1 : 0,
                            has_splash: config.hasSplash ? 1 : 0
                        )
                        return nv_splash_apple_create_with_config(&raw)
                    }
                }
            }
        }
        guard let created else {
            preconditionFailure("nv_splash_apple_create_with_config returned null")
        }
        self.handle = created
        self.ownsHandle = true
    }

    deinit {
        if ownsHandle {
            nv_splash_apple_destroy(handle)
        }
    }

    private static func withCString<R>(_ value: String?, _ body: (UnsafePointer<CChar>?) -> R) -> R {
        guard let value else { return body(nil) }
        return value.withCString(body)
    }

    /// Attaches the native splash overlay to a `UIWindow` (iOS) or `NSWindow` (macOS).
    public func attachWindow(_ window: AnyObject) {
        let ptr = Unmanaged.passUnretained(window).toOpaque()
        nv_splash_apple_attach_window_handle(handle, ptr)
    }

    /// Signals that the app rendered its first frame; auto-hides unless held or prevented.
    public func notifyFirstFrame() {
        nv_splash_apple_notify_first_frame_handle(handle)
    }

    /// Unconditionally dismisses the splash overlay even under manual hold.
    public func forceHide() {
        nv_splash_apple_force_hide_handle(handle)
    }

    /// Overrides OS reduce-motion detection (`nil` restores OS setting).
    public func setReduceMotionOverride(_ enabled: Bool?) {
        let raw: Int8 = enabled.map { $0 ? 1 : 0 } ?? -1
        nv_splash_apple_set_reduce_motion_override(handle, raw)
    }

    public func preventAutoHide(surface _: NvSurfaceToken) throws {
        let rc = nv_splash_apple_prevent_auto_hide(handle)
        if rc < 0 { throw DirectError.status(rc) }
    }

    public func hide(surface _: NvSurfaceToken, exit: SplashExit) throws {
        let rc = nv_splash_apple_hide(handle, exit.kind.rawValue, exit.durationMs, exit.scaleX1000)
        if rc < 0 { throw DirectError.status(rc) }
    }

    public func state(surface _: NvSurfaceToken) throws -> SplashState {
        var raw: UInt8 = 0
        let rc = nv_splash_apple_state(handle, &raw)
        if rc < 0 { throw DirectError.status(rc) }
        return try SplashState.decodeRaw(raw)
    }

    public func metrics(surface _: NvSurfaceToken) throws -> SplashMetrics {
        var raw = NvSplashAppleMetrics()
        let rc = nv_splash_apple_metrics(handle, &raw)
        if rc < 0 { throw DirectError.status(rc) }
        return SplashMetrics(
            visible: raw.visible != 0,
            hasIconRect: raw.has_icon_rect != 0,
            iconX: raw.icon_x,
            iconY: raw.icon_y,
            iconWidth: raw.icon_width,
            iconHeight: raw.icon_height,
            viewportWidth: raw.viewport_width,
            viewportHeight: raw.viewport_height
        )
    }
}

private let _nvDefaultSplashHost = NvLockedState<AppleSplashHost?>(nil)

private let _nvRegisterSplashOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: SplashDirectConstants.serviceId) {
        _nvDefaultSplashHost.withLock { slot in
            if let existing = slot { return existing }
            let host = AppleSplashHost()
            slot = host
            return host
        }
    }
}()

@inline(__always)
internal func _nvEnsureSplashRegistered() {
    _ = _nvRegisterSplashOnce
}
