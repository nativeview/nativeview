import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
#if os(watchOS)
import WatchKit
#elseif os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

// MARK: - Model A Layout Measurement, Viewport Sizing, Frame Pacing & Host-Written Scenes

extension NvSurfaceController {
    /// A surface showing `scene`, a scene the host writes itself, served in process by
    /// `SceneRuntime` instead of `libnv_runtime` (no app attached), under `surfaceId`.
    public convenience init(
        scene: SceneSurface,
        surfaceId: UInt32? = nil,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry()
    ) throws {
        let id = SceneRuntime.shared.register(scene, surfaceId: surfaceId)
        try self.init(surfaceId: id, getInterface: nvNoAppInterface, runtimeApi: SceneRuntime.api, components: components)
    }
    /// Queries ABI v6 `measure_surface(constraints, NV_MEASURE_FLAG_DRY_RUN | (unspecified ? NV_MEASURE_FLAG_IDEAL : 0))`
    /// and converts finite `first_baseline` / `last_baseline` (`NaN` -> `nil`).
    public func measureSurface(proposal: ProposedViewSize) -> NvSurfaceMeasurement {
        let isUnspecified = proposal.width == nil && proposal.height == nil
        let maxW: Float = if let w = proposal.width, w.isFinite { Float(max(0, w)) } else { .infinity }
        let maxH: Float = if let h = proposal.height, h.isFinite { Float(max(0, h)) } else { .infinity }
        let constraints = NvSizeConstraints(min_w: 0, min_h: 0, max_w: maxW, max_h: maxH)
        let flags = UInt32(NV_MEASURE_FLAG_DRY_RUN) | (isUnspecified ? UInt32(NV_MEASURE_FLAG_IDEAL) : 0)

        if let m = try? session.measureSurface(constraints: constraints, flags: flags),
           m.width.isFinite, m.height.isFinite
        {
            let zeroRequested = maxW == 0 && maxH == 0
            if store.frameId > 0 || m.width > 0 || m.height > 0 || zeroRequested {
                let first = m.first_baseline.isFinite ? CGFloat(m.first_baseline) : nil
                let last = m.last_baseline.isFinite ? CGFloat(m.last_baseline) : nil
                return NvSurfaceMeasurement(
                    size: CGSize(width: CGFloat(max(0, m.width)), height: CGFloat(max(0, m.height))),
                    firstBaseline: first,
                    lastBaseline: last
                )
            }
        }
        return fallbackMeasurement(proposal: proposal)
    }

    /// SwiftUI `sizeThatFits` convenience over `CGSize` (non-finite axes mean unspecified).
    public func measure(proposal: CGSize) -> CGSize {
        let proposed = ProposedViewSize(
            width: proposal.width.isFinite ? proposal.width : nil,
            height: proposal.height.isFinite ? proposal.height : nil
        )
        return measureSurface(proposal: proposed).size
    }

    private func fallbackMeasurement(proposal: ProposedViewSize) -> NvSurfaceMeasurement {
        let root = (try? session.withScene { scene -> CGSize? in
            guard let i = scene.index(of: .root), let r = scene.rect(i), r.width > 0, r.height > 0 else { return nil }
            return CGSize(width: CGFloat(r.width), height: CGFloat(r.height))
        }) ?? nil
        let natural = root ?? fallbackIntrinsicSize
        let w: CGFloat = if let pw = proposal.width, pw.isFinite { max(0, pw) } else { natural.width }
        let h: CGFloat = if let ph = proposal.height, ph.isFinite { max(0, ph) } else { natural.height }
        return NvSurfaceMeasurement(size: CGSize(width: w, height: h))
    }

    #if os(macOS)
    internal func attachMacWindowProbeView(_ view: NSView?) {
        macWindowProbeView = view
    }
    #endif

    /// Resolves and pushes the hosting screen/window's physical display corners masked to `surfaceFrame`.
    @discardableResult
    public func syncDisplayCorners(surfaceFrame: CGRect?) -> Bool {
        let corners: DisplayCornerRadii
        #if os(watchOS)
        let sb = WKInterfaceDevice.current().screenBounds
        let screen = NvDisplayCorners.inferAppleWatch(width: Float(sb.width), height: Float(sb.height))
        let f = (surfaceFrame != nil && surfaceFrame!.width > 0 && surfaceFrame!.height > 0) ? surfaceFrame! : CGRect(origin: .zero, size: sb.size)
        corners = NvDisplayCorners.maskForSurface(
            screen, windowWidth: Float(sb.width), windowHeight: Float(sb.height),
            surfaceX: Float(f.minX), surfaceY: Float(f.minY), surfaceWidth: Float(f.width), surfaceHeight: Float(f.height)
        )
        #elseif os(iOS)
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first
        let win = scene?.windows.first(where: \.isKeyWindow) ?? scene?.windows.first
        if let screen = win?.screen ?? scene?.screen {
            let sb = screen.bounds
            let sa = win?.safeAreaInsets ?? .zero
            var privateRadius: Float = 0
            #if NV_ALLOW_PRIVATE_APIS
            if nv_private_apis_allowed(),
               screen.responds(to: NSSelectorFromString("_displayCornerRadius")),
               let raw = screen.value(forKey: "_displayCornerRadius") as? CGFloat,
               raw.isFinite, raw > 0
            {
                privateRadius = Float(raw)
            }
            #endif
            let screenCorners: DisplayCornerRadii
            if privateRadius > 0 {
                screenCorners = .uniform(privateRadius, continuous: true)
            } else {
                let notchInset = Float(max(sa.top, max(sa.left, sa.right)))
                screenCorners = NvDisplayCorners.inferApplePhoneOrPad(
                    width: Float(sb.width), height: Float(sb.height), scale: Float(screen.scale),
                    safeTop: notchInset, isPad: UIDevice.current.userInterfaceIdiom == .pad,
                    safeBottom: Float(sa.bottom), safeLeft: Float(sa.left), safeRight: Float(sa.right)
                )
            }
            let rawFrame = (surfaceFrame != nil && surfaceFrame!.width > 0 && surfaceFrame!.height > 0)
                ? surfaceFrame!
                : CGRect(origin: .zero, size: win?.bounds.size ?? sb.size)
            let rectInScreen = win.map { $0.convert(rawFrame, to: screen.coordinateSpace) } ?? rawFrame
            corners = NvDisplayCorners.maskForSurface(
                screenCorners, windowWidth: Float(sb.width), windowHeight: Float(sb.height),
                surfaceX: Float(rectInScreen.minX - sb.minX),
                surfaceY: Float(rectInScreen.minY - sb.minY),
                surfaceWidth: Float(rectInScreen.width),
                surfaceHeight: Float(rectInScreen.height)
            )
        } else {
            corners = .zero
        }
        #elseif os(macOS)
        let probe = macWindowProbeView
        let win = probe?.window ?? NSApp?.keyWindow ?? NSApp?.mainWindow ?? NSApp?.windows.first(where: \.isVisible)
        if let win {
            let mask = win.styleMask
            let isBorderless = mask == .borderless || (!mask.contains(.titled) && !mask.contains(.hudWindow))
            let winCorners = NvDisplayCorners.inferMacWindow(
                isFullScreen: mask.contains(.fullScreen),
                isBorderless: isBorderless,
                isTitled: mask.contains(.titled) || mask.contains(.hudWindow),
                layerCornerRadius: Float(win.contentView?.superview?.layer?.cornerRadius ?? 0),
                osMajorVersion: ProcessInfo.processInfo.operatingSystemVersion.majorVersion
            )
            let winSize = win.frame.size
            let rect: CGRect
            if let probe, probe.window === win, probe.bounds.width > 0, probe.bounds.height > 0 {
                let viewInWin = probe.convert(probe.bounds, to: nil)
                rect = CGRect(
                    x: viewInWin.minX,
                    y: winSize.height - viewInWin.maxY,
                    width: viewInWin.width,
                    height: viewInWin.height
                )
            } else {
                let offsetY = mask.contains(.fullSizeContentView) ? 0 : max(0, winSize.height - win.contentLayoutRect.height)
                let f = (surfaceFrame != nil && surfaceFrame!.width > 0 && surfaceFrame!.height > 0)
                    ? surfaceFrame!
                    : CGRect(origin: .zero, size: win.contentLayoutRect.size)
                rect = CGRect(x: f.minX, y: offsetY + f.minY, width: f.width, height: f.height)
            }
            corners = NvDisplayCorners.maskForSurface(
                winCorners, windowWidth: Float(winSize.width), windowHeight: Float(winSize.height),
                surfaceX: Float(rect.minX), surfaceY: Float(rect.minY),
                surfaceWidth: Float(rect.width), surfaceHeight: Float(rect.height)
            )
        } else {
            corners = .zero
        }
        #else
        corners = .zero
        #endif
        return pushDisplayCorners(corners)
    }

    /// Propagates the hosting view's size (and display scale) to the runtime viewport.
    public func resize(_ size: CGSize, scale: CGFloat = 1, surfaceFrame: CGRect? = nil) {
        guard size.width > 0, size.height > 0 else { return }
        let safeScale = scale.isFinite && scale > 0 ? scale : 1
        syncDisplayCorners(surfaceFrame: surfaceFrame)
        try? session.setViewport(size, scale: safeScale)
        pump()
    }

    // MARK: Frames

    func schedulePump() {
        guard !pumpScheduled else { return }
        pumpScheduled = true
        DispatchQueue.main.async { [weak self] in
            self?.pumpScheduled = false
            self?.pump()
        }
    }

    func cancelTickTimer() { tickTimer?.cancel(); tickTimer = nil }

    private func armTickTimer(milliseconds delayMs: UInt32) {
        cancelTickTimer()
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + .milliseconds(Int(clamping: max(1, delayMs))), leeway: .milliseconds(1))
        timer.setEventHandler { [weak self] in
            guard let self, self.tickTimer === timer else { return }
            self.cancelTickTimer(); self.pump()
        }
        tickTimer = timer
        timer.resume()
    }

    private func syncTickPacing(demand: UInt32, nextTickMs: UInt32) {
        if demand == UInt32(NV_TICK_DEMAND_NEXT_FRAME) {
            let ms: UInt32 = 16
            onTickSchedule?(demand, ms); armTickTimer(milliseconds: ms)
        } else if demand == UInt32(NV_TICK_DEMAND_AFTER_MS) {
            let ms = max(1, nextTickMs)
            onTickSchedule?(demand, ms); armTickTimer(milliseconds: ms)
        } else {
            cancelTickTimer(); onTickSchedule?(UInt32(NV_TICK_DEMAND_IDLE), 0)
        }
    }

    /// Ticks the runtime, absorbs a published frame, forwards outbound events, and schedules pacing.
    public func pump() {
        cancelTickTimer()
        let now = ProcessInfo.processInfo.systemUptime
        let dt = lastTick == 0 ? 0 : Float(min(now - lastTick, 0.1))
        let outcome = (try? session.tickEx(dt: dt, nowMs: UInt64(max(0, now) * 1000)))
            ?? (changed: false, demand: UInt32(NV_TICK_DEMAND_IDLE), nextTickMs: 0)
        lastTick = outcome.demand == UInt32(NV_TICK_DEMAND_NEXT_FRAME) ? now : 0
        if outcome.changed {
            let focusedBefore = focusedNodeId
            store.sync()
            syncScrollPagingAfterFrame()
            settleOverlayFocus(focusedBefore: focusedBefore)
            if focusedNodeId != 0, !store.isFocusable(focusedNodeId) { setFocusedNode(0) }
        }
        isPaired = session.isPaired
        syncTickPacing(demand: outcome.demand, nextTickMs: outcome.nextTickMs)
        // One owned copy per batch: a handler may call back into the runtime, which ends the borrow.
        if let batch = try? session.drainEmittedEvents(), batch.event_count > 0, let onEvent,
           let owned = try? EventBatchBuilder.copy(from: batch) {
            for event in owned.events { onEvent(event) }
        }
    }
}
