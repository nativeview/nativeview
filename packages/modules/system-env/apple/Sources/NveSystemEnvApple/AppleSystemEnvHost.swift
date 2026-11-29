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
    // Strip ICU keyword suffixes (e.g. `@rg=dezzzz`, `@calendar=gregorian`) for canonical BCP-47.
    let baseId = rawId.split(separator: "@", maxSplits: 1).first.map(String.init) ?? rawId
    let bcp47 = (baseId.isEmpty ? "en-US" : baseId).replacingOccurrences(of: "_", with: "-")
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

    var fontScaleX1000: UInt16 = 1000
    if #available(macOS 11.0, *) {
        let bodyPt = Double(NSFont.preferredFont(forTextStyle: .body, options: [:]).pointSize)
        if bodyPt.isFinite && bodyPt > 0.0 {
            fontScaleX1000 = clampU16((bodyPt / 13.0) * 1000.0, min: 500, max: 3500)
        }
    }
    let scale = NSScreen.main?.backingScaleFactor ?? 2.0
    return RawThemeSnapshot(
        colorScheme: scheme,
        contrast: contrast,
        reducedMotion: reducedMotion,
        reducedTransparency: reducedTransparency,
        accentRgba: accentRgba,
        fontScaleX1000: fontScaleX1000,
        scaleFactorX100: clampU16(Double(scale) * 100.0, min: 50, max: 1000)
    )
}
#elseif canImport(UIKit) && !os(watchOS)
@MainActor
private func readUiKitThemeSnapshot() -> RawThemeSnapshot {
    var traits = UITraitCollection.current
    var displayScale: CGFloat = traits.displayScale
    for scene in UIApplication.shared.connectedScenes {
        guard let ws = scene as? UIWindowScene else { continue }
        for w in ws.windows {
            if w.isKeyWindow || !w.isHidden {
                traits = w.traitCollection
                displayScale = ws.screen.scale
                if w.isKeyWindow { break }
            }
        }
        if displayScale > 0 { break }
    }
    let scheme: RawColorScheme
    switch traits.userInterfaceStyle {
    case .dark: scheme = .dark
    case .light: scheme = .light
    default: scheme = .unspecified
    }
    let isHighContrast = UIAccessibility.isDarkerSystemColorsEnabled || traits.accessibilityContrast == .high
    let contrast: RawContrastLevel = isHighContrast ? .high : .standard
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
    let scaleOut = displayScale > 0 ? Double(displayScale) : 2.0
    return RawThemeSnapshot(
        colorScheme: scheme,
        contrast: contrast,
        reducedMotion: reducedMotion,
        reducedTransparency: reducedTransparency,
        accentRgba: accentRgba,
        fontScaleX1000: clampU16(fontScale * 1000.0, min: 500, max: 3500),
        scaleFactorX100: clampU16(scaleOut * 100.0, min: 50, max: 1000)
    )
}
#endif

/// Native Apple Direct-FFI system-environment leaf (`NSAppearance`/`UITraitCollection`, `Locale`, retained push).
public final class AppleSystemEnvHost: HybridSystemEnvHost, @unchecked Sendable {
    private final class State: @unchecked Sendable {
        let lock = NSLock()
        var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
        var observerGen: UInt64 = 0
        var centerObservers: [NSObjectProtocol] = []
        #if os(macOS)
        var distributedObservers: [NSObjectProtocol] = []
        var workspaceObservers: [NSObjectProtocol] = []
        var appearanceObservation: NSKeyValueObservation?
        #endif
    }

    private let state = State()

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
        state.lock.lock()
        let sink = state.eventSink
        state.lock.unlock()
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
        state.lock.lock()
        let sink = state.eventSink
        state.lock.unlock()
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        let snap = locale ?? currentLocaleSnapshot()
        return SystemEnvHostRegistration.emitLocaleChanged(sink: sink, target: target, locale: snap)
    }

    #if os(macOS)
    private static func tearDownObservers(
        center: [NSObjectProtocol],
        distributed: [NSObjectProtocol],
        workspace: [NSObjectProtocol],
        kvo: NSKeyValueObservation?
    ) {
        let nc = NotificationCenter.default
        for obs in center { nc.removeObserver(obs) }
        let dnc = DistributedNotificationCenter.default()
        for obs in distributed { dnc.removeObserver(obs) }
        let wnc = NSWorkspace.shared.notificationCenter
        for obs in workspace { wnc.removeObserver(obs) }
        kvo?.invalidate()
    }
    #else
    private static func tearDownObservers(center: [NSObjectProtocol]) {
        let nc = NotificationCenter.default
        for obs in center { nc.removeObserver(obs) }
    }
    #endif

    public func startObserving(sink: NveDirectEventSink) {
        stopObserving()
        let st = state
        st.lock.lock()
        st.eventSink = sink
        st.observerGen &+= 1
        let gen = st.observerGen
        st.lock.unlock()

        // Bind all notification callbacks to `OperationQueue.main` so AppKit/UIKit theme reads
        // execute directly on the main thread with zero AB-BA deadlock against `removeObserver`.
        let install: @Sendable () -> Void = { [weak self] in
            var newCenter: [NSObjectProtocol] = []
            let nc = NotificationCenter.default
            newCenter.append(nc.addObserver(forName: NSLocale.currentLocaleDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
                _ = self?.notifyLocaleChanged()
            })
            newCenter.append(nc.addObserver(forName: .NSSystemTimeZoneDidChange, object: nil, queue: .main) { [weak self] _ in
                _ = self?.notifyLocaleChanged()
            })

            #if os(macOS)
            var newDist: [NSObjectProtocol] = []
            let dnc = DistributedNotificationCenter.default()
            for name in ["AppleInterfaceThemeChangedNotification", "AppleColorPreferencesChangedNotification"] {
                newDist.append(dnc.addObserver(forName: Notification.Name(name), object: nil, queue: .main) { [weak self] _ in
                    _ = self?.notifyThemeChanged()
                })
            }
            var newWs: [NSObjectProtocol] = []
            let wnc = NSWorkspace.shared.notificationCenter
            newWs.append(wnc.addObserver(
                forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                _ = self?.notifyThemeChanged()
            })
            let kvoObj: NSKeyValueObservation? = MainActor.assumeIsolated {
                NSApp?.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
                    _ = self?.notifyThemeChanged()
                }
            }
            #elseif canImport(UIKit) && !os(watchOS)
            for name in [
                UIAccessibility.reduceMotionStatusDidChangeNotification,
                UIAccessibility.reduceTransparencyStatusDidChangeNotification,
                UIAccessibility.darkerSystemColorsStatusDidChangeNotification,
                UIContentSizeCategory.didChangeNotification,
            ] {
                newCenter.append(nc.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    _ = self?.notifyThemeChanged()
                })
            }
            #endif

            st.lock.lock()
            let stillCurrent = (st.observerGen == gen)
            if stillCurrent {
                st.centerObservers = newCenter
                #if os(macOS)
                st.distributedObservers = newDist
                st.workspaceObservers = newWs
                st.appearanceObservation = kvoObj
                #endif
            }
            st.lock.unlock()

            if !stillCurrent {
                #if os(macOS)
                Self.tearDownObservers(center: newCenter, distributed: newDist, workspace: newWs, kvo: kvoObj)
                #else
                Self.tearDownObservers(center: newCenter)
                #endif
            }
        }
        if Thread.isMainThread {
            install()
        } else {
            DispatchQueue.main.async(execute: install)
        }

        // Seed retained snapshots immediately so newly mounted & hot-reloaded apps receive current state.
        _ = notifyThemeChanged()
        _ = notifyLocaleChanged()
    }

    public func stopObserving() {
        let st = state
        st.lock.lock()
        st.eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
        st.observerGen &+= 1
        let oldCenter = st.centerObservers
        st.centerObservers.removeAll()
        #if os(macOS)
        let oldDist = st.distributedObservers
        st.distributedObservers.removeAll()
        let oldWs = st.workspaceObservers
        st.workspaceObservers.removeAll()
        let oldKvo = st.appearanceObservation
        st.appearanceObservation = nil
        #endif
        st.lock.unlock()

        #if os(macOS)
        guard !oldCenter.isEmpty || !oldDist.isEmpty || !oldWs.isEmpty || oldKvo != nil else { return }
        if Thread.isMainThread {
            Self.tearDownObservers(center: oldCenter, distributed: oldDist, workspace: oldWs, kvo: oldKvo)
        } else {
            nonisolated(unsafe) let c = oldCenter
            nonisolated(unsafe) let d = oldDist
            nonisolated(unsafe) let w = oldWs
            DispatchQueue.main.async {
                Self.tearDownObservers(center: c, distributed: d, workspace: w, kvo: oldKvo)
            }
        }
        #else
        guard !oldCenter.isEmpty else { return }
        if Thread.isMainThread {
            Self.tearDownObservers(center: oldCenter)
        } else {
            nonisolated(unsafe) let c = oldCenter
            DispatchQueue.main.async {
                Self.tearDownObservers(center: c)
            }
        }
        #endif
    }
}
