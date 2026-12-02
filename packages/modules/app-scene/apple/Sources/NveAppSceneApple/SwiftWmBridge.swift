import AppSceneHybridAbi
import CNveAbi
import Darwin

/// Dynamic handle to `libnve_runtime`'s single-source `nve_wm_*` C ABI (`[INV:single-source-generated-abi]`)
/// when `libnve_runtime` is loaded in the process, eliminating duplicate WindowManager logic (B10).
internal final class SwiftWmBridge: @unchecked Sendable {
    typealias CreateFn = @convention(c) () -> OpaquePointer?
    typealias DestroyFn = @convention(c) (OpaquePointer?) -> Void
    typealias SetPresenceFn = @convention(c) (OpaquePointer?, UInt8) -> Int32
    typealias EffectivePresenceFn = @convention(c) (OpaquePointer?) -> UInt8
    typealias OpenFn = @convention(c) (OpaquePointer?, UInt32, UnsafePointer<NveWmOpenDesc>, UnsafePointer<UInt8>?, Int) -> Int32
    typealias CloseFn = @convention(c) (OpaquePointer?, UInt32, UnsafeMutablePointer<UInt32>?, Int, UnsafeMutablePointer<Int>?) -> Int32
    typealias ReqCloseFn = @convention(c) (OpaquePointer?, UInt32, UnsafeMutablePointer<UInt8>?) -> Int32
    typealias RespCloseFn = @convention(c) (OpaquePointer?, UInt32, UInt8, UnsafeMutablePointer<UInt32>?, Int, UnsafeMutablePointer<Int>?) -> Int32
    typealias FocusFn = @convention(c) (OpaquePointer?, UInt32, UnsafeMutablePointer<UInt32>?) -> Int32
    typealias SetTitleFn = @convention(c) (OpaquePointer?, UInt32, UnsafePointer<UInt8>?, Int) -> Int32
    typealias SetBoundsFn = @convention(c) (OpaquePointer?, UInt32, NveWmRect, Float) -> Int32
    typealias SetStateFn = @convention(c) (OpaquePointer?, UInt32, UInt8) -> Int32
    typealias DrainEventsFn = @convention(c) (OpaquePointer?, UnsafeMutablePointer<NveWmEvent>?, Int, UnsafeMutablePointer<Int>?) -> Int32

    private let handle: OpaquePointer
    private let destroyFn: DestroyFn
    private let setPresenceFn: SetPresenceFn
    private let effectivePresenceFn: EffectivePresenceFn
    private let openFn: OpenFn
    private let closeFn: CloseFn
    private let reqCloseFn: ReqCloseFn
    private let respCloseFn: RespCloseFn
    private let focusFn: FocusFn
    private let setTitleFn: SetTitleFn
    private let setBoundsFn: SetBoundsFn
    private let setStateFn: SetStateFn
    private let drainEventsFn: DrainEventsFn

    init?() {
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        guard
            let sCreate = dlsym(rtldDefault, "nve_wm_create"),
            let sDestroy = dlsym(rtldDefault, "nve_wm_destroy"),
            let sSetPres = dlsym(rtldDefault, "nve_wm_set_presence"),
            let sEffPres = dlsym(rtldDefault, "nve_wm_effective_presence"),
            let sOpen = dlsym(rtldDefault, "nve_wm_open_window"),
            let sClose = dlsym(rtldDefault, "nve_wm_close_window"),
            let sReqClose = dlsym(rtldDefault, "nve_wm_request_close"),
            let sRespClose = dlsym(rtldDefault, "nve_wm_respond_close_request"),
            let sFocus = dlsym(rtldDefault, "nve_wm_focus_window"),
            let sSetTitle = dlsym(rtldDefault, "nve_wm_set_title"),
            let sSetBounds = dlsym(rtldDefault, "nve_wm_set_bounds"),
            let sSetState = dlsym(rtldDefault, "nve_wm_set_scene_state"),
            let sDrain = dlsym(rtldDefault, "nve_wm_drain_events")
        else { return nil }
        let create = unsafeBitCast(sCreate, to: CreateFn.self)
        guard let h = create() else { return nil }
        self.handle = h
        self.destroyFn = unsafeBitCast(sDestroy, to: DestroyFn.self)
        self.setPresenceFn = unsafeBitCast(sSetPres, to: SetPresenceFn.self)
        self.effectivePresenceFn = unsafeBitCast(sEffPres, to: EffectivePresenceFn.self)
        self.openFn = unsafeBitCast(sOpen, to: OpenFn.self)
        self.closeFn = unsafeBitCast(sClose, to: CloseFn.self)
        self.reqCloseFn = unsafeBitCast(sReqClose, to: ReqCloseFn.self)
        self.respCloseFn = unsafeBitCast(sRespClose, to: RespCloseFn.self)
        self.focusFn = unsafeBitCast(sFocus, to: FocusFn.self)
        self.setTitleFn = unsafeBitCast(sSetTitle, to: SetTitleFn.self)
        self.setBoundsFn = unsafeBitCast(sSetBounds, to: SetBoundsFn.self)
        self.setStateFn = unsafeBitCast(sSetState, to: SetStateFn.self)
        self.drainEventsFn = unsafeBitCast(sDrain, to: DrainEventsFn.self)
    }

    deinit { destroyFn(handle) }

    func drainEvents() {
        var scratch = [NveWmEvent](repeating: NveWmEvent(), count: 32)
        var n = 0
        while drainEventsFn(handle, &scratch, scratch.count, &n) == 0 && n > 0 {
            if n < scratch.count { break }
        }
    }

    func setPresence(_ raw: UInt8) { _ = setPresenceFn(handle, raw); drainEvents() }
    func effectivePresence() -> UInt8 { effectivePresenceFn(handle) }

    func openWindow(_ sid: UInt32, spec: SurfaceOpenSpec) -> Int32 {
        var desc = NveWmOpenDesc()
        desc.presentation_kind = Self.roleToPres(spec.role)
        desc.modal = (spec.role == .sheet || (spec.flags & (1 << 4)) != 0) ? 1 : 0
        desc.always_on_top = ((spec.flags & (1 << 3)) != 0) ? 1 : 0
        desc.follow_active_space = spec.followActiveSpace ? 1 : 0
        desc.parent_surface_id = spec.parentSurfaceId
        desc.flags = spec.flags
        desc.state = SceneState.normal.rawValue
        desc.anchor_kind = spec.anchorKind.rawValue
        desc.preferred_edge = spec.preferredEdge.rawValue
        desc.chrome = spec.chrome.rawValue
        desc.sizing = spec.sizing.rawValue
        desc.dismiss = spec.dismiss.rawValue
        desc.material = spec.material.rawValue
        desc.anchor_id = spec.anchorId
        desc.bounds = NveWmRect(x: spec.initialBounds.x, y: spec.initialBounds.y, width: spec.initialBounds.width, height: spec.initialBounds.height)
        if let ar = spec.anchorRect {
            desc.has_anchor_rect = 1
            desc.anchor_rect = NveWmRect(x: ar.x, y: ar.y, width: ar.width, height: ar.height)
        }
        let titleBytes = Array(spec.title.utf8)
        let rc = titleBytes.withUnsafeBufferPointer { buf in
            openFn(handle, sid, &desc, buf.baseAddress, buf.count)
        }
        drainEvents()
        return rc
    }

    func closeWindow(_ sid: UInt32) -> (Int32, [UInt32]) {
        var out = [UInt32](repeating: 0, count: 64)
        var cnt = 0
        let rc = closeFn(handle, sid, &out, out.count, &cnt)
        drainEvents()
        return (rc, Array(out.prefix(min(cnt, out.count))))
    }

    func requestClose(_ sid: UInt32) -> (Int32, Bool) {
        var emitted: UInt8 = 0
        let rc = reqCloseFn(handle, sid, &emitted)
        drainEvents()
        return (rc, emitted != 0)
    }

    func respondClose(_ sid: UInt32, allow: Bool) -> (Int32, [UInt32]) {
        var out = [UInt32](repeating: 0, count: 64)
        var cnt = 0
        let rc = respCloseFn(handle, sid, allow ? 1 : 0, &out, out.count, &cnt)
        drainEvents()
        return (rc, Array(out.prefix(min(cnt, out.count))))
    }

    func focusWindow(_ sid: UInt32) -> Int32 {
        var blocker: UInt32 = 0
        let rc = focusFn(handle, sid, &blocker)
        drainEvents()
        return rc
    }

    func setTitle(_ sid: UInt32, _ title: String) -> Int32 {
        let bytes = Array(title.utf8)
        let rc = bytes.withUnsafeBufferPointer { buf in setTitleFn(handle, sid, buf.baseAddress, buf.count) }
        drainEvents()
        return rc
    }

    func setBounds(_ sid: UInt32, _ b: ScreenRect, scale: Float) -> Int32 {
        let rc = setBoundsFn(handle, sid, NveWmRect(x: b.x, y: b.y, width: b.width, height: b.height), scale)
        drainEvents()
        return rc
    }

    func setSceneState(_ sid: UInt32, _ state: SceneState) -> Int32 {
        let rc = setStateFn(handle, sid, state.rawValue)
        drainEvents()
        return rc
    }

    private static func roleToPres(_ role: SurfaceRole) -> UInt8 {
        switch role {
        case .primary: return UInt8(NVE_WM_PRES_PRIMARY)
        case .secondary: return UInt8(NVE_WM_PRES_SECONDARY)
        case .floatingPanel: return UInt8(NVE_WM_PRES_FLOATING_PANEL)
        case .pictureInPicture: return UInt8(NVE_WM_PRES_PIP)
        case .anchoredFlyout: return UInt8(NVE_WM_PRES_ANCHORED_FLYOUT)
        case .sheet: return UInt8(NVE_WM_PRES_SHEET)
        }
    }
}
