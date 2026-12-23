import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import QuartzCore
import SwiftUI
#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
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

    /// Propagates the hosting view's size (and display scale) to the runtime viewport.
    public func resize(_ size: CGSize, scale: CGFloat = 1) {
        guard size.width > 0, size.height > 0 else { return }
        let safeScale = scale.isFinite && scale > 0 ? scale : 1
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
        timer.schedule(deadline: .now() + .milliseconds(Int(max(1, delayMs))), leeway: .milliseconds(1))
        timer.setEventHandler { [weak self] in
            guard let self, self.tickTimer === timer else { return }
            self.cancelTickTimer(); self.pump()
        }
        tickTimer = timer
        timer.resume()
    }

    private func syncTickPacing(demand: UInt32, nextTickMs: UInt32) {
        if demand == UInt32(NV_TICK_DEMAND_NEXT_FRAME) {
            #if os(macOS)
            let ms = UInt32(max(1, 1000 / max(1, NSScreen.main?.maximumFramesPerSecond ?? 60)))
            #elseif os(iOS) || os(tvOS)
            let ms = UInt32(max(1, 1000 / max(1, UIScreen.main.maximumFramesPerSecond)))
            #else
            let ms: UInt32 = 16
            #endif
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
        #if os(watchOS)
        let now = ProcessInfo.processInfo.systemUptime
        #else
        let now = CACurrentMediaTime()
        #endif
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
        if let batch = try? session.drainEmittedEvents(), batch.event_count > 0, let onEvent,
           let reader = try? EventBatchReader.validate(batch: batch) {
            for event in reader.decodeEvents() { onEvent(event) }
        }
    }
}
