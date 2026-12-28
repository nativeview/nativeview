import AppSceneHybridAbi
import CNvAbi
import Foundation
import NativeViewAppSceneAppleCore
import NativeViewHost
import NativeViewHostAbi

private final class AppSceneStringCollector {
    var value = ""
}

private let swiftAppSceneCollectStr: nv_as_apple_str_cb = { ctx, ptr, len in
    guard let ctx, let ptr, len > 0 else { return }
    let box = Unmanaged<AppSceneStringCollector>.fromOpaque(ctx).takeUnretainedValue()
    let bytes = UnsafeBufferPointer(start: ptr, count: len)
    box.value = String(decoding: bytes, as: UTF8.self)
}

private func displayInfoFromC(_ raw: NvAsAppleDisplayInfo) -> DisplayInfo {
    DisplayInfo(
        displayId: raw.display_id,
        boundsX: raw.bounds_x,
        boundsY: raw.bounds_y,
        boundsWidth: raw.bounds_width,
        boundsHeight: raw.bounds_height,
        workX: raw.work_x,
        workY: raw.work_y,
        workWidth: raw.work_width,
        workHeight: raw.work_height,
        scaleFactor: raw.scale_factor,
        isPrimary: raw.is_primary != 0,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0
    )
}

private let swiftOnDisplaysChanged: nv_as_apple_displays_changed_cb = { ctx, ptr, count in
    guard let ctx else { return }
    let box = Unmanaged<DirectEventSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    var displays: [DisplayInfo] = []
    if let ptr, count > 0 {
        displays.reserveCapacity(count)
        let buf = UnsafeBufferPointer(start: ptr, count: count)
        for item in buf {
            displays.append(displayInfoFromC(item))
        }
    }
    box.emit { sink in
        _ = AppSceneHostRegistration.emitDisplaysChanged(
            sink: sink,
            target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
            displays: displays
        )
    }
}

private func makeSwiftAppSceneCallbacks(_ box: DirectEventSinkBox) -> NvAsAppleCallbacks {
    NvAsAppleCallbacks(
        ctx: Unmanaged.passUnretained(box).toOpaque(),
        on_displays_changed: swiftOnDisplaysChanged,
        on_flyout_dismissed: nil
    )
}

private func checkAppSceneCoreStatus(_ rc: Int32) throws {
    if rc != NV_AS_APPLE_OK {
        throw DirectError.status(rc)
    }
}

/// Optional SwiftUI / AppKit surface coordinator hooks for multi-surface realization.
public protocol NvAppSceneSurfaceDelegate: AnyObject, Sendable {
    func onOpenSurface(surfaceId: UInt32, spec: SurfaceOpenSpec)
    func onShowSurface(surfaceId: UInt32, spec: SurfaceOpenSpec)
    func onHibernateSurface(surfaceId: UInt32)
    func onCloseSurface(surfaceId: UInt32)
    func onFocusSurface(surfaceId: UInt32)
    func onSetSurfaceTitle(surfaceId: UInt32, title: String)
    func onSetSurfaceBounds(surfaceId: UInt32, bounds: ScreenRect)
    func onSetSurfaceState(surfaceId: UInt32, state: SceneState)
    func onReanchorFlyout(surfaceId: UInt32, spec: FlyoutReanchorSpec)
    func onRequestAppQuit()
}

private struct SwiftSurfaceRecord {
    var spec: SurfaceOpenSpec
    var hibernated: Bool
    var closePending: Bool
}

/// Swift 6 `AppSceneProvider` leaf wrapping canonical `NativeViewAppSceneAppleCore` and delegating
/// window lifecycle to `libnv_runtime`'s single-source `nv_wm_*` whenever loaded.
public final class NvAppSceneAppleHost: AppSceneProvider, @unchecked Sendable {
    private let sinkBox: DirectEventSinkBox
    private let core: OpaquePointer?
    private let wm: SwiftWmBridge?
    private let stateLock = NSLock()
    private var requestedPresence: AppPresence = .standard
    private var nextSurfaceId: UInt32 = 2
    private var surfaces: [UInt32: SwiftSurfaceRecord] = [:]
    private var singletons: [String: UInt32] = [:]
    private weak var surfaceDelegate: NvAppSceneSurfaceDelegate?

    public init(
        eventSink: NvDirectEventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil),
        delegate: NvAppSceneSurfaceDelegate? = nil
    ) {
        let box = DirectEventSinkBox(eventSink)
        self.sinkBox = box
        self.surfaceDelegate = delegate
        self.wm = SwiftWmBridge()
        self.core = nv_as_apple_core_create(makeSwiftAppSceneCallbacks(box))
    }

    public func shutdown() {
        sinkBox.invalidate()
        nv_as_apple_core_shutdown(core)
    }

    deinit {
        sinkBox.invalidate()
        nv_as_apple_core_destroy(core)
    }

    public func setEventSink(_ sink: NvDirectEventSink) {
        sinkBox.set(sink)
        if sink.emit_fn != nil {
            nv_as_apple_core_set_callbacks(core, makeSwiftAppSceneCallbacks(sinkBox))
        }
    }

    public func setDelegate(_ delegate: NvAppSceneSurfaceDelegate?) {
        stateLock.lock()
        defer { stateLock.unlock() }
        surfaceDelegate = delegate
    }

    private func presenceArgsLocked() -> (AppPresence, UInt8) {
        if let wm {
            let eff = wm.effectivePresence()
            return (requestedPresence, eff == AppPresence.standard.rawValue ? 1 : 0)
        }
        let hasPromo = surfaces.values.contains {
            !$0.hibernated && ($0.spec.role == .primary || $0.spec.role == .secondary)
        }
        return (requestedPresence, hasPromo ? 1 : 0)
    }

    private func applyPresenceUnlocked(_ args: (AppPresence, UInt8)) throws {
        let rc = nv_as_apple_set_presence(core, args.0.rawValue, args.1)
        #if os(macOS)
        try checkAppSceneCoreStatus(rc)
        #else
        _ = rc
        #endif
    }

    private func validateOpenSpec(_ spec: SurfaceOpenSpec) throws {
        try AppSceneValidation.validateOpenSpec(spec)
    }

    public func capabilities(surface: NvSurfaceToken) throws -> AppSceneCapabilities {
        _ = surface
        var raw = NvAsAppleCapabilities()
        nv_as_apple_capabilities(&raw)
        return AppSceneCapabilities(
            supportsMultiSurface: raw.supports_multi_surface != 0,
            supportsAccessoryMode: raw.supports_accessory_mode != 0,
            supportsAnchoredFlyout: raw.supports_anchored_flyout != 0,
            supportsStatusItemAnchor: raw.supports_status_item_anchor != 0,
            supportsGlobalPositioning: raw.supports_global_positioning != 0,
            supportsSheet: raw.supports_sheet != 0,
            supportsPip: raw.supports_pip != 0,
            supportsBackdropMaterial: raw.supports_backdrop_material != 0,
            supportsAppBadge: raw.supports_app_badge != 0,
            reserved0: 0, reserved1: 0, reserved2: 0
        )
    }

    public func setAppPresence(surface: NvSurfaceToken, presence: AppPresence) throws {
        _ = surface
        stateLock.lock()
        requestedPresence = presence
        wm?.setPresence(presence.rawValue)
        let args = presenceArgsLocked()
        stateLock.unlock()

        try applyPresenceUnlocked(args)
        sinkBox.emit { sink in
            _ = AppSceneHostRegistration.emitPresenceChanged(
                sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), presence: presence)
        }
    }

    public func setAppProgress(surface: NvSurfaceToken, progress: AppProgress) throws {
        switch progress {
        case .clear: nv_as_apple_set_progress(core, 0, 0, 0, 0, 0)
        case .indeterminate: nv_as_apple_set_progress(core, 1, 1, 0, 0, 0)
        case .normal(let n): nv_as_apple_set_progress(core, 1, 0, 0, 0, n)
        case .error(let n): nv_as_apple_set_progress(core, 1, 0, 1, 0, n)
        case .warning(let n): nv_as_apple_set_progress(core, 1, 0, 0, 1, n)
        }
    }

    public func setAppBadge(surface: NvSurfaceToken, label: String?) throws {
        _ = surface
        try AppSceneValidation.validateBadge(label)
        let rc: Int32
        if let label {
            let bytes = Array(label.utf8)
            rc = bytes.withUnsafeBufferPointer { buf in
                nv_as_apple_set_badge(core, 1, buf.baseAddress, buf.count)
            }
        } else {
            rc = nv_as_apple_set_badge(core, 0, nil, 0)
        }
        try checkAppSceneCoreStatus(rc)
    }

    public func requestAppQuit(surface: NvSurfaceToken) throws {
        _ = surface
        stateLock.lock()
        let del = surfaceDelegate
        stateLock.unlock()
        del?.onRequestAppQuit()
    }

    public func openSurface(surface: NvSurfaceToken, spec: SurfaceOpenSpec) throws -> UInt32 {
        _ = surface
        try validateOpenSpec(spec)
        stateLock.lock()
        let del = surfaceDelegate
        if spec.singleton, let existing = singletons[spec.surfaceKey], var rec = surfaces[existing] {
            let wasHib = rec.hibernated
            rec.hibernated = false
            let preservedSpec = rec.spec
            surfaces[existing] = rec
            if wasHib { _ = wm?.setSceneState(existing, .normal) }
            _ = wm?.focusWindow(existing)
            let args = presenceArgsLocked()
            stateLock.unlock()
            try? applyPresenceUnlocked(args)
            if wasHib {
                del?.onShowSurface(surfaceId: existing, spec: preservedSpec)
                sinkBox.emit { sink in
                    _ = AppSceneHostRegistration.emitSurfaceStateChanged(
                        sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                        surfaceId: existing, state: .normal)
                    _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                        sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                        surfaceId: existing, kind: .shown)
                }
            } else {
                del?.onFocusSurface(surfaceId: existing)
            }
            sinkBox.emit { sink in
                _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                    sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                    surfaceId: existing, kind: .focused)
            }
            return existing
        }

        let sid = nextSurfaceId
        nextSurfaceId &+= 1
        if nextSurfaceId == 0 { nextSurfaceId = 1 }
        if let wm, wm.openWindow(sid, spec: spec) != 0 {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        surfaces[sid] = SwiftSurfaceRecord(spec: spec, hibernated: false, closePending: false)
        if spec.singleton { singletons[spec.surfaceKey] = sid }
        let args = presenceArgsLocked()
        stateLock.unlock()

        try? applyPresenceUnlocked(args)
        del?.onOpenSurface(surfaceId: sid, spec: spec)
        sinkBox.emit { sink in
            _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                surfaceId: sid, kind: .opened)
        }
        return sid
    }

    public func toggleSurface(surface: NvSurfaceToken, spec: SurfaceOpenSpec) throws -> UInt32? {
        try validateOpenSpec(spec)
        stateLock.lock()
        let existingVisible: (UInt32, Bool)? = {
            guard let sid = singletons[spec.surfaceKey], let rec = surfaces[sid], !rec.hibernated else {
                return nil
            }
            return (sid, !rec.spec.hibernateOnDismiss)
        }()
        stateLock.unlock()

        if let (sid, forceClose) = existingVisible {
            try closeSurface(surface: surface, surfaceId: sid, force: forceClose)
            return nil
        }
        var singletonSpec = spec
        singletonSpec.singleton = true
        return try openSurface(surface: surface, spec: singletonSpec)
    }

    private func recordClosedLocked(_ closedIds: [UInt32]) -> Bool {
        for cid in closedIds {
            if let removed = surfaces.removeValue(forKey: cid), removed.spec.singleton {
                singletons.removeValue(forKey: removed.spec.surfaceKey)
            }
        }
        return !closedIds.isEmpty && surfaces.isEmpty
    }

    public func closeSurface(surface: NvSurfaceToken, surfaceId: UInt32, force: Bool) throws {
        _ = surface
        guard surfaceId != 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        stateLock.lock()
        guard var rec = surfaces[surfaceId] else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let del = surfaceDelegate
        if !force && rec.spec.hibernateOnDismiss {
            let already = rec.hibernated
            rec.hibernated = true
            surfaces[surfaceId] = rec
            if !already { _ = wm?.setSceneState(surfaceId, .hibernated) }
            let args = presenceArgsLocked()
            stateLock.unlock()
            if !already {
                try? applyPresenceUnlocked(args)
                del?.onHibernateSurface(surfaceId: surfaceId)
                sinkBox.emit { sink in
                    _ = AppSceneHostRegistration.emitSurfaceStateChanged(
                        sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                        surfaceId: surfaceId, state: .hibernated)
                    _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                        sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                        surfaceId: surfaceId, kind: .hibernated)
                }
            }
            return
        }
        if !force {
            let emitted: Bool
            if let wm {
                let (rc, em) = wm.requestClose(surfaceId)
                if rc != 0 {
                    stateLock.unlock()
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                emitted = em
            } else {
                emitted = !rec.closePending
            }
            rec.closePending = true
            surfaces[surfaceId] = rec
            stateLock.unlock()
            if emitted {
                sinkBox.emit { sink in
                    _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                        sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                        surfaceId: surfaceId, kind: .closeRequested)
                }
            }
            return
        }
        var closedIds = [surfaceId]
        if let wm {
            let (rc, ids) = wm.closeWindow(surfaceId)
            if rc != 0 {
                stateLock.unlock()
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            closedIds = ids
        }
        let clearProgress = recordClosedLocked(closedIds)
        let args = presenceArgsLocked()
        stateLock.unlock()

        if clearProgress { try setAppProgress(surface: surface, progress: .clear) }
        try? applyPresenceUnlocked(args)
        for cid in closedIds {
            del?.onCloseSurface(surfaceId: cid)
            sinkBox.emit { sink in
                _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                    sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                    surfaceId: cid, kind: .closed)
            }
        }
    }

    public func focusSurface(surface: NvSurfaceToken, surfaceId: UInt32) throws {
        _ = surface
        stateLock.lock()
        guard surfaces[surfaceId] != nil else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let wm, wm.focusWindow(surfaceId) != 0 {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let del = surfaceDelegate
        stateLock.unlock()
        del?.onFocusSurface(surfaceId: surfaceId)
        sinkBox.emit { sink in
            _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                surfaceId: surfaceId, kind: .focused)
        }
    }

    public func setSurfaceTitle(surface: NvSurfaceToken, surfaceId: UInt32, title: String) throws {
        _ = surface
        guard surfaceId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try AppSceneValidation.validateTitle(title)
        stateLock.lock()
        guard var rec = surfaces[surfaceId] else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let wm, wm.setTitle(surfaceId, title) != 0 {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        rec.spec.title = title
        surfaces[surfaceId] = rec
        let del = surfaceDelegate
        stateLock.unlock()
        del?.onSetSurfaceTitle(surfaceId: surfaceId, title: title)
    }

    public func setSurfaceBounds(surface: NvSurfaceToken, surfaceId: UInt32, bounds: ScreenRect) throws {
        _ = surface
        guard surfaceId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try AppSceneValidation.validateRect(bounds, requirePositive: true)
        stateLock.lock()
        guard var rec = surfaces[surfaceId] else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let wm, wm.setBounds(surfaceId, bounds, scale: 1.0) != 0 {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        rec.spec.initialBounds = bounds
        surfaces[surfaceId] = rec
        let del = surfaceDelegate
        stateLock.unlock()
        del?.onSetSurfaceBounds(surfaceId: surfaceId, bounds: bounds)
        sinkBox.emit { sink in
            _ = AppSceneHostRegistration.emitSurfaceBoundsChanged(
                sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                update: SurfaceBoundsUpdate(
                    surfaceId: surfaceId, x: bounds.x, y: bounds.y,
                    width: bounds.width, height: bounds.height, scaleFactor: 1.0))
        }
    }

    public func setSurfaceState(surface: NvSurfaceToken, surfaceId: UInt32, state: SceneState) throws {
        _ = surface
        stateLock.lock()
        guard var rec = surfaces[surfaceId] else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let wm, wm.setSceneState(surfaceId, state) != 0 {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        rec.hibernated = (state == .hibernated)
        surfaces[surfaceId] = rec
        let args = presenceArgsLocked()
        let del = surfaceDelegate
        stateLock.unlock()
        try? applyPresenceUnlocked(args)
        del?.onSetSurfaceState(surfaceId: surfaceId, state: state)
        sinkBox.emit { sink in
            _ = AppSceneHostRegistration.emitSurfaceStateChanged(
                sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                surfaceId: surfaceId, state: state)
        }
    }

    public func reanchorFlyout(surface: NvSurfaceToken, spec: FlyoutReanchorSpec) throws {
        _ = surface
        try AppSceneValidation.validateReanchorSpec(spec)
        stateLock.lock()
        guard var rec = surfaces[spec.surfaceId], rec.spec.role == .anchoredFlyout else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        rec.spec.anchorKind = spec.anchorKind
        rec.spec.anchorId = spec.anchorId
        if spec.anchorKind == .surfaceRect {
            rec.spec.parentSurfaceId = spec.anchorId
        }
        rec.spec.anchorRect = spec.anchorRect
        rec.spec.preferredEdge = spec.preferredEdge
        surfaces[spec.surfaceId] = rec
        let del = surfaceDelegate
        stateLock.unlock()
        del?.onReanchorFlyout(surfaceId: spec.surfaceId, spec: spec)
    }

    public func respondCloseRequest(surface: NvSurfaceToken, surfaceId: UInt32, allow: Bool) throws {
        _ = surface
        stateLock.lock()
        guard var rec = surfaces[surfaceId], rec.closePending else {
            stateLock.unlock()
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let del = surfaceDelegate
        var closedIds: [UInt32] = []
        if let wm {
            let (rc, ids) = wm.respondClose(surfaceId, allow: allow)
            if rc != 0 {
                stateLock.unlock()
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            closedIds = ids
        } else if allow {
            closedIds = [surfaceId]
        }
        var presenceArgs: (AppPresence, UInt8)?
        let clearProgress = allow && recordClosedLocked(closedIds)
        if allow {
            presenceArgs = presenceArgsLocked()
        } else {
            rec.closePending = false
            surfaces[surfaceId] = rec
        }
        stateLock.unlock()
        if clearProgress { try setAppProgress(surface: surface, progress: .clear) }
        if let presenceArgs { try? applyPresenceUnlocked(presenceArgs) }
        for cid in closedIds {
            del?.onCloseSurface(surfaceId: cid)
            sinkBox.emit { sink in
                _ = AppSceneHostRegistration.emitSurfaceLifecycle(
                    sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                    surfaceId: cid, kind: .closed)
            }
        }
    }

    public func listDisplays(surface: NvSurfaceToken) throws -> [DisplayInfo] {
        _ = surface
        var buf = [NvAsAppleDisplayInfo](repeating: NvAsAppleDisplayInfo(), count: 16)
        var total = buf.withUnsafeMutableBufferPointer { p in
            nv_as_apple_list_displays(p.baseAddress, p.count)
        }
        if total > buf.count {
            buf = [NvAsAppleDisplayInfo](repeating: NvAsAppleDisplayInfo(), count: total)
            total = buf.withUnsafeMutableBufferPointer { p in
                nv_as_apple_list_displays(p.baseAddress, p.count)
            }
        }
        let n = min(total, buf.count)
        return (0..<n).map { displayInfoFromC(buf[$0]) }
    }

    #if os(macOS)
    public func activationPolicyForTesting() -> UInt8 { nv_as_apple_activation_policy() }

    public func badgeLabelForTesting() -> String? {
        let box = AppSceneStringCollector()
        let present = nv_as_apple_get_badge(
            swiftAppSceneCollectStr,
            Unmanaged.passUnretained(box).toOpaque()
        )
        return (present != 0 && !box.value.isEmpty) ? box.value : nil
    }

    public func notifyScreenParametersChangedForTesting() {
        nv_as_apple_notify_screen_parameters_changed_for_test(core)
    }
    #endif
}
