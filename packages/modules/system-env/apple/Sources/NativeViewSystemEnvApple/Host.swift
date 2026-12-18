import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSystemEnvAppleCore

private func readCoreThemeSnapshot() -> RawThemeSnapshot {
    var raw = NvSystemEnvAppleTheme()
    nv_system_env_apple_get_theme(&raw)
    let scheme: RawColorScheme = switch raw.color_scheme {
    case 2: .dark
    case 1: .light
    default: .unspecified
    }
    let contrast: RawContrastLevel = raw.contrast == 1 ? .high : .standard
    return RawThemeSnapshot(
        colorScheme: scheme,
        contrast: contrast,
        reducedMotion: raw.reduced_motion != 0,
        reducedTransparency: raw.reduced_transparency != 0,
        accentRgba: raw.accent_rgba,
        fontScaleX1000: raw.font_scale_x1000,
        scaleFactorX100: raw.scale_factor_x100
    )
}

private func readCoreLocaleSnapshot() -> LocaleSnapshot {
    final class Box {
        var value = LocaleSnapshot(
            tag: "en-US",
            language: "en",
            region: "US",
            textDirection: .ltr,
            uses24hClock: false,
            timezone: "UTC"
        )
    }
    let box = Box()
    let ctx = Unmanaged.passUnretained(box).toOpaque()
    nv_system_env_apple_get_locale({ ctx, tagPtr, tagLen, langPtr, langLen, regPtr, regLen, isRtl, uses24h, tzPtr, tzLen in
        guard let ctx else { return }
        let out = Unmanaged<Box>.fromOpaque(ctx).takeUnretainedValue()
        let decode = { (p: UnsafePointer<UInt8>?, n: Int) -> String in
            guard let p, n > 0 else { return "" }
            return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
        }
        out.value = LocaleSnapshot(
            tag: decode(tagPtr, tagLen),
            language: decode(langPtr, langLen),
            region: decode(regPtr, regLen),
            textDirection: isRtl != 0 ? .rtl : .ltr,
            uses24hClock: uses24h != 0,
            timezone: decode(tzPtr, tzLen)
        )
    }, ctx)
    return box.value
}

/// Single-source scale clamping helpers backed by `NativeViewSystemEnvAppleCore` (`theme_helpers_c.h`).
public enum SystemEnvClamp {
    /// Clamps a logical font scale into `[500, 3500]` milli-units (`1000` when invalid).
    public static func fontScaleX1000(_ factor: Double) -> UInt16 {
        nv_system_env_apple_clamp_font_scale_x1000(factor)
    }

    /// Clamps a display scale factor (DPR) into `[50, 800]` centi-units (`100` when invalid).
    public static func scaleFactorX100(_ factor: Double) -> UInt16 {
        nv_system_env_apple_clamp_scale_factor_x100(factor)
    }
}

/// Native Apple Direct-FFI system-environment leaf backed by canonical `NativeViewSystemEnvAppleCore`.
public final class AppleSystemEnvHost: SystemEnvProvider, Sendable {
    private struct State {
        var eventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
        var observer: NvOpaqueHandle?
    }

    private let state = NvLockedState(State())

    public init() {}

    deinit {
        stopObserving()
        let obs = state.withLock { s -> NvOpaqueHandle? in
            let current = s.observer
            s.observer = nil
            return current
        }
        if let obs {
            nv_system_env_apple_observer_destroy(obs.raw)
        }
    }

    public func getTheme(surface _: NvSurfaceToken) throws -> RawThemeSnapshot {
        readCoreThemeSnapshot()
    }

    public func getLocale(surface _: NvSurfaceToken) throws -> LocaleSnapshot {
        readCoreLocaleSnapshot()
    }

    @discardableResult
    public func notifyThemeChanged(
        _ snapshot: RawThemeSnapshot? = nil,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        let sink = state.withLockUnchecked { $0.eventSink }
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        let snap = snapshot ?? readCoreThemeSnapshot()
        return SystemEnvHostRegistration.emitThemeChanged(sink: sink, target: target, snapshot: snap)
    }

    @discardableResult
    public func notifyLocaleChanged(
        _ locale: LocaleSnapshot? = nil,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        let sink = state.withLockUnchecked { $0.eventSink }
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        let snap = locale ?? readCoreLocaleSnapshot()
        return SystemEnvHostRegistration.emitLocaleChanged(sink: sink, target: target, locale: snap)
    }

    public func startObserving(sink: NvDirectEventSink) {
        let obs = state.withLock { s -> NvOpaqueHandle? in
            s.eventSink = sink
            if s.observer == nil {
                let ctx = Unmanaged.passUnretained(self).toOpaque()
                s.observer = nv_system_env_apple_observer_create(
                    { ctx in
                        guard let ctx else { return }
                        let host = Unmanaged<AppleSystemEnvHost>.fromOpaque(ctx).takeUnretainedValue()
                        _ = host.notifyThemeChanged()
                    },
                    { ctx in
                        guard let ctx else { return }
                        let host = Unmanaged<AppleSystemEnvHost>.fromOpaque(ctx).takeUnretainedValue()
                        _ = host.notifyLocaleChanged()
                    },
                    ctx
                ).map(NvOpaqueHandle.init)
            }
            return s.observer
        }

        if let obs {
            nv_system_env_apple_observer_start(obs.raw)
        }
        // Seed retained snapshots immediately so newly mounted & hot-reloaded apps receive current state.
        _ = notifyThemeChanged()
        _ = notifyLocaleChanged()
    }

    public func stopObserving() {
        let obs = state.withLock { s -> NvOpaqueHandle? in
            s.eventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
            return s.observer
        }
        if let obs {
            nv_system_env_apple_observer_stop(obs.raw)
        }
    }
}

private let _nvDefaultSystemEnvHost = NvLockedState<AppleSystemEnvHost?>(nil)

private func _nvSharedDefaultSystemEnvHost() -> AppleSystemEnvHost {
    _nvDefaultSystemEnvHost.withLock { slot in
        if let existing = slot { return existing }
        let host = AppleSystemEnvHost()
        slot = host
        return host
    }
}

private let _nvRegisterSystemEnvOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: SystemEnvDirectConstants.serviceId) {
        _nvSharedDefaultSystemEnvHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: SystemEnvDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultSystemEnvHost().startObserving(sink: hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureSystemEnvRegistered() {
    _ = _nvRegisterSystemEnvOnce
}
