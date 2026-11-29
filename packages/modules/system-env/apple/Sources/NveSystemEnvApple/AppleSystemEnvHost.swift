import CNveAbi
import Foundation
import NveHost
import NveHostAbi

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#elseif os(watchOS)
import WatchKit
#endif

private func packRgbaFloat(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat) -> UInt32 {
    let clamp = { (v: CGFloat) -> UInt32 in
        let clamped = max(0.0, min(1.0, Double(v)))
        return UInt32((clamped * 255.0).rounded()) & 0xFF
    }
    return (clamp(r) << 24) | (clamp(g) << 16) | (clamp(b) << 8) | clamp(a)
}

private func clampU16(_ v: Double, min minVal: UInt16, max maxVal: UInt16) -> UInt16 {
    if !v.isFinite || v <= Double(minVal) { return minVal }
    if v >= Double(maxVal) { return maxVal }
    return UInt16(v.rounded())
}

private func currentLocaleSnapshot() -> LocaleSnapshot {
    let locale = Locale.autoupdatingCurrent
    let rawId = locale.identifier.isEmpty ? "en-US" : locale.identifier
    let bcp47 = rawId.replacingOccurrences(of: "_", with: "-")
    let language = locale.language.languageCode?.identifier ?? "en"
    let region = locale.region?.identifier ?? ""
    let dir: TextDirection = Locale.Language(identifier: bcp47).characterDirection == .rightToLeft ? .rtl : .ltr
    let timeFmt = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: locale) ?? ""
    let uses24h = !timeFmt.contains("a")
    let tz = TimeZone.autoupdatingCurrent.identifier
    return LocaleSnapshot(
        tag: bcp47,
        language: language,
        region: region,
        textDirection: dir,
        uses24hClock: uses24h,
        timezone: tz.isEmpty ? "UTC" : tz
    )
}

#if os(macOS)
@MainActor
private func readMacThemeSnapshot() -> RawThemeSnapshot {
    let appearance = NSApp?.effectiveAppearance ?? NSAppearance.currentDrawing()
    let match = appearance.bestMatch(from: [.darkAqua, .aqua, .vibrantDark, .vibrantLight])
    let scheme: RawColorScheme = (match == .darkAqua || match == .vibrantDark) ? .dark : .light
    let ws = NSWorkspace.shared
    let contrast: RawContrastLevel = ws.accessibilityDisplayShouldIncreaseContrast ? .high : .standard
    let reducedMotion = ws.accessibilityDisplayShouldReduceMotion
    let reducedTransparency = ws.accessibilityDisplayShouldReduceTransparency

    var accentRgba: UInt32 = 0x007A_FFFF
    if let srgb = NSColor.controlAccentColor.usingColorSpace(.sRGB) {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 1
        srgb.getRed(&r, green: &g, blue: &b, alpha: &a)
        accentRgba = packRgbaFloat(r, g, b, a)
    }

    let scale = NSScreen.main?.backingScaleFactor ?? 2.0
    return RawThemeSnapshot(
        colorScheme: scheme,
        contrast: contrast,
        reducedMotion: reducedMotion,
        reducedTransparency: reducedTransparency,
        accentRgba: accentRgba,
        fontScaleX1000: 1000,
        scaleFactorX100: clampU16(Double(scale) * 100.0, min: 50, max: 1000)
    )
}
#elseif canImport(UIKit) && !os(watchOS)
@MainActor
private func readUiKitThemeSnapshot() -> RawThemeSnapshot {
    let traits = UITraitCollection.current
    let scheme: RawColorScheme
    switch traits.userInterfaceStyle {
    case .dark: scheme = .dark
    case .light: scheme = .light
    default: scheme = .unspecified
    }
    let contrast: RawContrastLevel = traits.accessibilityContrast == .high ? .high : .standard
    let reducedMotion = UIAccessibility.isReduceMotionEnabled
    let reducedTransparency = UIAccessibility.isReduceTransparencyEnabled

    var accentRgba: UInt32 = 0x007A_FFFF
    let resolvedTint = UIColor.tintColor.resolvedColor(with: traits)
    var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 1
    if resolvedTint.getRed(&r, green: &g, blue: &b, alpha: &a) {
        accentRgba = packRgbaFloat(r, g, b, a)
    }

    let scaled17 = UIFontMetrics.default.scaledValue(for: 17.0, compatibleWith: traits)
    let fontScale = Double(scaled17) / 17.0
    let displayScale = traits.displayScale > 0 ? Double(traits.displayScale) : 2.0
    return RawThemeSnapshot(
        colorScheme: scheme,
        contrast: contrast,
        reducedMotion: reducedMotion,
        reducedTransparency: reducedTransparency,
        accentRgba: accentRgba,
        fontScaleX1000: clampU16(fontScale * 1000.0, min: 250, max: 5000),
        scaleFactorX100: clampU16(displayScale * 100.0, min: 50, max: 1000)
    )
}
#endif

/// Native Apple Direct-FFI system-environment leaf (`NSAppearance`/`UITraitCollection`, `Locale`, retained push).
public final class AppleSystemEnvHost: HybridSystemEnvHost, @unchecked Sendable {
    private let lock = NSLock()
    private var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
    private var centerObservers: [NSObjectProtocol] = []
    #if os(macOS)
    private var distributedObservers: [NSObjectProtocol] = []
    private var workspaceObservers: [NSObjectProtocol] = []
    private var appearanceObservation: NSKeyValueObservation?
    #endif

    public init() {}

    deinit {
        stopObserving()
    }

    public func getTheme(surface _: NveSurfaceToken) throws -> RawThemeSnapshot {
        #if os(macOS)
        if Thread.isMainThread {
            return MainActor.assumeIsolated { readMacThemeSnapshot() }
        }
        return DispatchQueue.main.sync {
            MainActor.assumeIsolated { readMacThemeSnapshot() }
        }
        #elseif canImport(UIKit) && !os(watchOS)
        if Thread.isMainThread {
            return MainActor.assumeIsolated { readUiKitThemeSnapshot() }
        }
        return DispatchQueue.main.sync {
            MainActor.assumeIsolated { readUiKitThemeSnapshot() }
        }
        #elseif os(watchOS)
        let scale = Double(WKInterfaceDevice.current().screenScale)
        return RawThemeSnapshot(
            colorScheme: .dark,
            contrast: .standard,
            reducedMotion: false,
            reducedTransparency: false,
            accentRgba: 0x007A_FFFF,
            fontScaleX1000: 1000,
            scaleFactorX100: clampU16(scale * 100.0, min: 50, max: 1000)
        )
        #else
        return RawThemeSnapshot(
            colorScheme: .unspecified,
            contrast: .standard,
            reducedMotion: false,
            reducedTransparency: false,
            accentRgba: 0x007A_FFFF,
            fontScaleX1000: 1000,
            scaleFactorX100: 100
        )
        #endif
    }

    public func getLocale(surface _: NveSurfaceToken) throws -> LocaleSnapshot {
        currentLocaleSnapshot()
    }

    @discardableResult
    public func notifyThemeChanged(
        _ snapshot: RawThemeSnapshot? = nil,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        lock.lock()
        let sink = eventSink
        lock.unlock()
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        let snap: RawThemeSnapshot
        if let provided = snapshot {
            snap = provided
        } else if let current = try? getTheme(surface: target) {
            snap = current
        } else {
            return ModStatus.internalError.rawValue
        }
        return SystemEnvHostRegistration.emitThemeChanged(sink: sink, target: target, snapshot: snap)
    }

    @discardableResult
    public func notifyLocaleChanged(
        _ locale: LocaleSnapshot? = nil,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        lock.lock()
        let sink = eventSink
        lock.unlock()
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        let snap = locale ?? currentLocaleSnapshot()
        return SystemEnvHostRegistration.emitLocaleChanged(sink: sink, target: target, locale: snap)
    }

    public func startObserving(sink: NveDirectEventSink) {
        stopObserving()
        var newCenter: [NSObjectProtocol] = []
        let nc = NotificationCenter.default
        newCenter.append(nc.addObserver(forName: NSLocale.currentLocaleDidChangeNotification, object: nil, queue: nil) { [weak self] _ in
            _ = self?.notifyLocaleChanged()
        })
        newCenter.append(nc.addObserver(forName: .NSSystemTimeZoneDidChange, object: nil, queue: nil) { [weak self] _ in
            _ = self?.notifyLocaleChanged()
        })

        #if os(macOS)
        var newDist: [NSObjectProtocol] = []
        let dnc = DistributedNotificationCenter.default()
        for name in ["AppleInterfaceThemeChangedNotification", "AppleColorPreferencesChangedNotification"] {
            newDist.append(dnc.addObserver(forName: Notification.Name(name), object: nil, queue: nil) { [weak self] _ in
                _ = self?.notifyThemeChanged()
            })
        }
        var newWs: [NSObjectProtocol] = []
        let wnc = NSWorkspace.shared.notificationCenter
        newWs.append(wnc.addObserver(
            forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification,
            object: nil,
            queue: nil
        ) { [weak self] _ in
            _ = self?.notifyThemeChanged()
        })
        let kvo: NSKeyValueObservation? = {
            if Thread.isMainThread {
                return MainActor.assumeIsolated {
                    NSApp?.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
                        _ = self?.notifyThemeChanged()
                    }
                }
            }
            return DispatchQueue.main.sync {
                MainActor.assumeIsolated {
                    NSApp?.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
                        _ = self?.notifyThemeChanged()
                    }
                }
            }
        }()
        #elseif canImport(UIKit) && !os(watchOS)
        for name in [
            UIAccessibility.reduceMotionStatusDidChangeNotification,
            UIAccessibility.reduceTransparencyStatusDidChangeNotification,
            UIAccessibility.darkerSystemColorsStatusDidChangeNotification,
            UIContentSizeCategory.didChangeNotification,
        ] {
            newCenter.append(nc.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in
                _ = self?.notifyThemeChanged()
            })
        }
        #endif

        lock.lock()
        eventSink = sink
        centerObservers = newCenter
        #if os(macOS)
        distributedObservers = newDist
        workspaceObservers = newWs
        appearanceObservation = kvo
        #endif
        lock.unlock()

        // Seed retained snapshots immediately so newly mounted & hot-reloaded apps receive current state.
        _ = notifyThemeChanged()
        _ = notifyLocaleChanged()
    }

    public func stopObserving() {
        lock.lock()
        eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
        let oldCenter = centerObservers
        centerObservers.removeAll()
        #if os(macOS)
        let oldDist = distributedObservers
        distributedObservers.removeAll()
        let oldWs = workspaceObservers
        workspaceObservers.removeAll()
        let oldKvo = appearanceObservation
        appearanceObservation = nil
        #endif
        lock.unlock()

        let nc = NotificationCenter.default
        for obs in oldCenter {
            nc.removeObserver(obs)
        }
        #if os(macOS)
        let dnc = DistributedNotificationCenter.default()
        for obs in oldDist {
            dnc.removeObserver(obs)
        }
        let wnc = NSWorkspace.shared.notificationCenter
        for obs in oldWs {
            wnc.removeObserver(obs)
        }
        oldKvo?.invalidate()
        #endif
    }
}
