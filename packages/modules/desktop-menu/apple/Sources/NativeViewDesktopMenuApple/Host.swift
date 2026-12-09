import CNvAbi
import DesktopMenuHybridAbi
import Foundation
import NativeViewDesktopMenuAppleCore
import NativeViewHost
import NativeViewHostAbi

private final class StringCollector {
    var value = ""
}

private let swiftCollectStr: nv_dm_apple_str_cb = { ctx, ptr, len in
    guard let ctx, let ptr, len > 0 else { return }
    let box = Unmanaged<StringCollector>.fromOpaque(ctx).takeUnretainedValue()
    let bytes = UnsafeBufferPointer(start: ptr, count: len)
    box.value = String(decoding: bytes, as: UTF8.self)
}

private func anchorFromC(_ raw: NvDmCTrayAnchorRect) -> TrayAnchorRect {
    TrayAnchorRect(
        x: raw.x,
        y: raw.y,
        width: raw.width,
        height: raw.height,
        scaleFactor: raw.scale_factor,
        displayId: raw.display_id,
        barEdge: BarEdge(rawValue: raw.bar_edge) ?? .unknown,
        isExact: raw.is_exact != 0,
        reserved0: 0,
        reserved1: 0
    )
}

private let swiftOnMenuAction: nv_dm_apple_menu_action_cb = { ctx, sid, rgen, sourceRaw, targetSid, iid in
    guard let ctx, let source = MenuEventSource(rawValue: sourceRaw) else { return }
    let box = Unmanaged<DirectEventSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    box.emit { sink in
        _ = DesktopMenuHostRegistration.emitMenuAction(
            sink: sink,
            target: NvSurfaceToken(surface_id: sid, reload_gen: rgen),
            source: source,
            surfaceId: targetSid,
            itemId: iid
        )
    }
}

private let swiftOnContextClosed: nv_dm_apple_ctx_closed_cb = { ctx, sid, rgen, reqId in
    guard let ctx else { return }
    let box = Unmanaged<DirectEventSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    box.emit { sink in
        _ = DesktopMenuHostRegistration.emitContextMenuClosed(
            sink: sink,
            target: NvSurfaceToken(surface_id: sid, reload_gen: rgen),
            requestId: reqId
        )
    }
}

private let swiftOnTrayActivated: nv_dm_apple_tray_activated_cb = { ctx, sid, rgen, tid, trigRaw, anchorPtr in
    guard let ctx, let trig = TrayTrigger(rawValue: trigRaw) else { return }
    let box = Unmanaged<DirectEventSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    let anchor = anchorPtr.map { anchorFromC($0.pointee) } ?? TrayAnchorRect()
    box.emit { sink in
        _ = DesktopMenuHostRegistration.emitTrayActivated(
            sink: sink,
            target: NvSurfaceToken(surface_id: sid, reload_gen: rgen),
            trayId: tid,
            trigger: trig,
            anchor: anchor
        )
    }
}

private let swiftOnTrayAvailabilityChanged: nv_dm_apple_tray_availability_cb = { ctx, available in
    guard let ctx else { return }
    let box = Unmanaged<DirectEventSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    box.emit { sink in
        _ = DesktopMenuHostRegistration.emitTrayAvailabilityChanged(
            sink: sink,
            target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
            available: available != 0
        )
    }
}

private func makeSwiftAppleCallbacks(_ box: DirectEventSinkBox) -> NvDmAppleCallbacks {
    NvDmAppleCallbacks(
        ctx: Unmanaged.passUnretained(box).toOpaque(),
        on_menu_action: swiftOnMenuAction,
        on_context_menu_closed: swiftOnContextClosed,
        on_tray_activated: swiftOnTrayActivated,
        on_tray_availability_changed: swiftOnTrayAvailabilityChanged
    )
}

private func withPackedAppleItems<R>(
    _ items: [MenuItemSpec],
    _ body: (UnsafePointer<NvDmCItemView>?, Int) throws -> R
) rethrows -> R {
    if items.isEmpty {
        return try body(nil, 0)
    }
    var bytes: [UInt8] = []
    var ranges: [(lblOff: Int, lblLen: Int, accOff: Int, accLen: Int)] = []
    ranges.reserveCapacity(items.count)
    for item in items {
        let lblOff = bytes.count
        bytes.append(contentsOf: item.label.utf8)
        let lblLen = bytes.count - lblOff
        let accOff = bytes.count
        bytes.append(contentsOf: item.accelerator.utf8)
        let accLen = bytes.count - accOff
        ranges.append((lblOff, lblLen, accOff, accLen))
    }
    if bytes.isEmpty { bytes.append(0) }
    return try bytes.withUnsafeBufferPointer { buf in
        let base = buf.baseAddress!
        var packed: [NvDmCItemView] = []
        packed.reserveCapacity(items.count)
        for (i, item) in items.enumerated() {
            let r = ranges[i]
            packed.append(NvDmCItemView(
                id: item.id,
                parent_id: item.parentId,
                kind: item.kind.rawValue,
                role: item.role.rawValue,
                enabled: item.enabled ? 1 : 0,
                checked: item.checked ? 1 : 0,
                radio_group: item.radioGroup,
                label: r.lblLen > 0 ? base.advanced(by: r.lblOff) : nil,
                label_len: r.lblLen,
                accelerator: r.accLen > 0 ? base.advanced(by: r.accOff) : nil,
                accelerator_len: r.accLen
            ))
        }
        return try packed.withUnsafeBufferPointer { pbuf in
            try body(pbuf.baseAddress, pbuf.count)
        }
    }
}

private func withPackedAppleFrames<R>(
    _ frames: [TrayIconFrame],
    _ body: (UnsafePointer<NvDmCTrayFrameView>?, Int) throws -> R
) rethrows -> R {
    if frames.isEmpty {
        return try body(nil, 0)
    }
    var bytes: [UInt8] = []
    var ranges: [(off: Int, len: Int)] = []
    ranges.reserveCapacity(frames.count)
    for f in frames {
        let off = bytes.count
        bytes.append(contentsOf: f.rgba)
        ranges.append((off, bytes.count - off))
    }
    if bytes.isEmpty { bytes.append(0) }
    return try bytes.withUnsafeBufferPointer { buf in
        let base = buf.baseAddress!
        var packed: [NvDmCTrayFrameView] = []
        packed.reserveCapacity(frames.count)
        for (i, f) in frames.enumerated() {
            let r = ranges[i]
            packed.append(NvDmCTrayFrameView(
                width: f.width,
                height: f.height,
                scale_x100: f.scaleX100,
                rgba: r.len > 0 ? base.advanced(by: r.off) : nil,
                rgba_len: r.len
            ))
        }
        return try packed.withUnsafeBufferPointer { pbuf in
            try body(pbuf.baseAddress, pbuf.count)
        }
    }
}

private func checkCoreStatus(_ rc: Int32) throws {
    if rc != NV_DM_APPLE_OK {
        throw DirectError.status(rc)
    }
}

/// Swift 6 `HybridDesktopMenuHost` leaf for `hosts/swiftui-kit` wrapping canonical `NativeViewDesktopMenuAppleCore`.
public final class NvDesktopMenuAppleHost: HybridDesktopMenuHost, Sendable {
    private let sinkBox: DirectEventSinkBox
    private let coreHandle: NvOpaqueHandle?
    private var core: OpaquePointer? { coreHandle?.raw }

    public init(
        eventSink: NvDirectEventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil),
        applyToNSApp: Bool = true
    ) {
        let box = DirectEventSinkBox(eventSink)
        self.sinkBox = box
        self.coreHandle = nv_dm_apple_host_create(applyToNSApp ? 1 : 0, makeSwiftAppleCallbacks(box)).map(NvOpaqueHandle.init)
    }

    /// Invalidates the event sink immediately and detaches owned AppKit menus/trays/popups on main.
    public func shutdown() {
        sinkBox.invalidate()
        nv_dm_apple_host_shutdown(coreHandle?.raw)
    }

    deinit {
        sinkBox.invalidate()
        nv_dm_apple_host_destroy(coreHandle?.raw)
    }

    public func setEventSink(_ sink: NvDirectEventSink) {
        sinkBox.set(sink)
        if sink.emit_fn != nil {
            nv_dm_apple_host_set_callbacks(core, makeSwiftAppleCallbacks(sinkBox))
        }
    }

    public func capabilities(surface: NvSurfaceToken) throws -> DesktopMenuCapabilities {
        _ = surface
        var raw = NvDmCCapabilities()
        nv_dm_apple_capabilities(&raw)
        return DesktopMenuCapabilities(
            hasAppMenuBar: raw.has_app_menu_bar != 0,
            hasWindowMenuBar: raw.has_window_menu_bar != 0,
            hasNativeContextMenu: raw.has_native_context_menu != 0,
            hasSystemTray: raw.has_system_tray != 0,
            hasTrayTitle: raw.has_tray_title != 0,
            hasTrayAnchorRect: raw.has_tray_anchor_rect != 0,
            hasTraySplitClicks: raw.has_tray_split_clicks != 0,
            reserved: 0
        )
    }

    public func setAppMenu(surface: NvSurfaceToken, items: [MenuItemSpec]) throws {
        _ = surface
        try withPackedAppleItems(items) { ptr, count in
            try checkCoreStatus(nv_dm_apple_set_app_menu(core, ptr, count))
        }
    }

    public func setWindowMenu(surface: NvSurfaceToken, surfaceId: UInt32, items: [MenuItemSpec]) throws {
        _ = surface
        try withPackedAppleItems(items) { ptr, count in
            try checkCoreStatus(nv_dm_apple_set_window_menu(core, surfaceId, ptr, count))
        }
    }

    public func updateItem(surface: NvSurfaceToken, patch: MenuItemPatch) throws {
        _ = surface
        let lblBytes: [UInt8] = patch.label.map { Array($0.utf8) } ?? []
        let rc: Int32 = lblBytes.withUnsafeBufferPointer { buf in
            var raw = NvDmApplePatch(
                item_id: patch.itemId,
                has_label: patch.label != nil ? 1 : 0,
                has_enabled: patch.enabled != nil ? 1 : 0,
                has_checked: patch.checked != nil ? 1 : 0,
                enabled: (patch.enabled ?? false) ? 1 : 0,
                checked: (patch.checked ?? false) ? 1 : 0,
                label: buf.baseAddress,
                label_len: buf.count
            )
            return nv_dm_apple_update_item(core, &raw)
        }
        try checkCoreStatus(rc)
    }

    public func showContextMenu(surface: NvSurfaceToken, req: ContextMenuRequest) throws {
        try withPackedAppleItems(req.items) { ptr, count in
            var raw = NvDmAppleContextMenuReq(
                request_id: req.requestId,
                target_surface_id: req.surfaceId,
                surface_id: surface.surface_id,
                reload_gen: surface.reload_gen,
                x: req.x,
                y: req.y,
                items: ptr,
                item_count: count
            )
            try checkCoreStatus(nv_dm_apple_show_context_menu(core, &raw))
        }
    }

    public func setTrayIcon(surface: NvSurfaceToken, spec: TrayIconSpec) throws {
        _ = surface
        let titleBytes = Array(spec.title.utf8)
        let tipBytes = Array(spec.tooltip.utf8)
        let a11yBytes = Array(spec.accessibleLabel.utf8)
        let rc: Int32 = withPackedAppleItems(spec.menuItems) { itemsPtr, itemsCount in
            withPackedAppleFrames(spec.iconFrames) { framesPtr, framesCount in
                titleBytes.withUnsafeBufferPointer { titleBuf in
                    tipBytes.withUnsafeBufferPointer { tipBuf in
                        a11yBytes.withUnsafeBufferPointer { a11yBuf in
                            var raw = NvDmAppleTraySpec(
                                tray_id: spec.trayId,
                                title: titleBuf.baseAddress,
                                title_len: titleBuf.count,
                                tooltip: tipBuf.baseAddress,
                                tooltip_len: tipBuf.count,
                                accessible_label: a11yBuf.baseAddress,
                                accessible_label_len: a11yBuf.count,
                                frames: framesPtr,
                                frame_count: framesCount,
                                is_template: spec.isTemplate ? 1 : 0,
                                visible: spec.visible ? 1 : 0,
                                menu_on_left_click: spec.menuOnLeftClick ? 1 : 0,
                                menu_items: itemsPtr,
                                menu_item_count: itemsCount
                            )
                            return nv_dm_apple_set_tray_icon(core, &raw)
                        }
                    }
                }
            }
        }
        try checkCoreStatus(rc)
    }

    public func updateTrayIcon(surface: NvSurfaceToken, patch: TrayIconPatch) throws {
        _ = surface
        let titleBytes: [UInt8] = patch.title.map { Array($0.utf8) } ?? []
        let tipBytes: [UInt8] = patch.tooltip.map { Array($0.utf8) } ?? []
        let rc: Int32 = titleBytes.withUnsafeBufferPointer { titleBuf in
            tipBytes.withUnsafeBufferPointer { tipBuf in
                var raw = NvDmCTrayPatchView(
                    tray_id: patch.trayId,
                    has_title: patch.title != nil ? 1 : 0,
                    has_tooltip: patch.tooltip != nil ? 1 : 0,
                    has_visible: patch.visible != nil ? 1 : 0,
                    visible: (patch.visible ?? false) ? 1 : 0,
                    title: titleBuf.baseAddress,
                    title_len: titleBuf.count,
                    tooltip: tipBuf.baseAddress,
                    tooltip_len: tipBuf.count
                )
                return nv_dm_apple_update_tray_icon(core, &raw)
            }
        }
        try checkCoreStatus(rc)
    }

    public func removeTrayIcon(surface: NvSurfaceToken, trayId: UInt32) throws {
        _ = surface
        try checkCoreStatus(nv_dm_apple_remove_tray_icon(core, trayId))
    }

    public func getTrayAnchorRect(surface: NvSurfaceToken, trayId: UInt32) throws -> TrayAnchorRect? {
        _ = surface
        var raw = NvDmCTrayAnchorRect()
        let rc = nv_dm_apple_get_tray_anchor_rect(core, trayId, &raw)
        if rc == NV_DM_APPLE_OK_NONE {
            return nil
        }
        try checkCoreStatus(rc)
        return anchorFromC(raw)
    }

    #if os(macOS)
    /// Test helper: triggers the real AppKit `NSMenuItem` target-action for `itemId`.
    @discardableResult
    public func performItemActionForTesting(itemId: UInt32) -> Bool {
        nv_dm_apple_perform_item_action(core, itemId) != 0
    }

    /// Test helper: triggers the real `NSStatusBarButton` click path for `trayId`.
    @discardableResult
    public func performTrayClickForTesting(trayId: UInt32, trigger: TrayTrigger) -> Bool {
        nv_dm_apple_perform_tray_click(core, trayId, trigger.rawValue) != 0
    }

    /// Test helper: inspects a live `NSMenuItem`'s `(title, enabled, checked)`.
    public func inspectItemForTesting(itemId: UInt32) -> (title: String, enabled: Bool, checked: Bool)? {
        var enabled: UInt8 = 0
        var checked: UInt8 = 0
        let titleBox = StringCollector()
        let found = nv_dm_apple_inspect_item(
            core,
            itemId,
            &enabled,
            &checked,
            nil,
            swiftCollectStr,
            Unmanaged.passUnretained(titleBox).toOpaque(),
            nil,
            nil
        )
        guard found != 0 else { return nil }
        return (titleBox.value, enabled != 0, checked != 0)
    }

    /// Test helper: inspects a live `NSMenuItem`'s `(keyEquivalent, modifierMaskRawValue)`.
    public func inspectKeyEquivalentForTesting(itemId: UInt32) -> (keyEquivalent: String, modifierMask: UInt)? {
        var modMask: UInt64 = 0
        let keyBox = StringCollector()
        let found = nv_dm_apple_inspect_item(
            core,
            itemId,
            nil,
            nil,
            &modMask,
            nil,
            nil,
            swiftCollectStr,
            Unmanaged.passUnretained(keyBox).toOpaque()
        )
        guard found != 0 else { return nil }
        return (keyBox.value, UInt(modMask))
    }

    /// Test helper: inspects live tray title, tooltip, visibility, menu_on_left_click, and rep count.
    public func inspectTrayForTesting(trayId: UInt32) -> (
        title: String,
        tooltip: String,
        visible: Bool,
        menuOnLeftClick: Bool,
        hasStatusItemMenu: Bool,
        repCount: Int
    )? {
        var visible: UInt8 = 0
        var menuOnLeft: UInt8 = 0
        var hasSiMenu: UInt8 = 0
        var repCount: Int = 0
        let titleBox = StringCollector()
        let tipBox = StringCollector()
        let found = nv_dm_apple_inspect_tray(
            core,
            trayId,
            &visible,
            &menuOnLeft,
            &hasSiMenu,
            &repCount,
            swiftCollectStr,
            Unmanaged.passUnretained(titleBox).toOpaque(),
            swiftCollectStr,
            Unmanaged.passUnretained(tipBox).toOpaque()
        )
        guard found != 0 else { return nil }
        return (titleBox.value, tipBox.value, visible != 0, menuOnLeft != 0, hasSiMenu != 0, repCount)
    }

    /// Test helper: inspects a live tray `NSImage` point size.
    public func inspectTrayImageSizeForTesting(trayId: UInt32) -> (width: Double, height: Double)? {
        var w: Double = 0
        var h: Double = 0
        guard nv_dm_apple_inspect_tray_image_size(core, trayId, &w, &h) != 0 else { return nil }
        return (w, h)
    }

    public func hasTrayIconForTesting(trayId: UInt32) -> Bool {
        nv_dm_apple_has_tray_icon(core, trayId) != 0
    }
    #endif
}
