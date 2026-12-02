import CNveAbi
import Foundation
import NveDesktopMenuAppleCore
import NveHost

private final class SwiftSinkBox: @unchecked Sendable {
    private let lock = NSLock()
    private var alive = true
    private var sink: NveDirectEventSink

    init(_ sink: NveDirectEventSink) {
        self.sink = sink
    }

    func set(_ next: NveDirectEventSink) {
        lock.lock()
        defer { lock.unlock() }
        if alive { sink = next }
    }

    func invalidate() {
        lock.lock()
        defer { lock.unlock() }
        alive = false
        sink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
    }

    func snapshot() -> NveDirectEventSink? {
        lock.lock()
        defer { lock.unlock() }
        guard alive, sink.emit_fn != nil else { return nil }
        return sink
    }
}

private final class StringCollector {
    var value = ""
}

private let swiftCollectStr: nve_dm_apple_str_cb = { ctx, ptr, len in
    guard let ctx, let ptr, len > 0 else { return }
    let box = Unmanaged<StringCollector>.fromOpaque(ctx).takeUnretainedValue()
    let bytes = UnsafeBufferPointer(start: ptr, count: len)
    box.value = String(decoding: bytes, as: UTF8.self)
}

private let swiftOnMenuAction: nve_dm_apple_menu_action_cb = { ctx, sid, rgen, sourceRaw, wid, iid in
    guard let ctx else { return }
    let box = Unmanaged<SwiftSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    guard let sink = box.snapshot(), let source = MenuEventSource(rawValue: sourceRaw) else { return }
    _ = DesktopMenuHostRegistration.emitMenuAction(
        sink: sink,
        target: NveSurfaceToken(surface_id: sid, reload_gen: rgen),
        source: source,
        windowId: wid,
        itemId: iid
    )
}

private let swiftOnContextClosed: nve_dm_apple_ctx_closed_cb = { ctx, sid, rgen, reqId in
    guard let ctx else { return }
    let box = Unmanaged<SwiftSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    guard let sink = box.snapshot() else { return }
    _ = DesktopMenuHostRegistration.emitContextMenuClosed(
        sink: sink,
        target: NveSurfaceToken(surface_id: sid, reload_gen: rgen),
        requestId: reqId
    )
}

private let swiftOnTrayActivated: nve_dm_apple_tray_activated_cb = { ctx, sid, rgen, tid, trigRaw, x, y in
    guard let ctx else { return }
    let box = Unmanaged<SwiftSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    guard let sink = box.snapshot(), let trig = TrayTrigger(rawValue: trigRaw) else { return }
    _ = DesktopMenuHostRegistration.emitTrayActivated(
        sink: sink,
        target: NveSurfaceToken(surface_id: sid, reload_gen: rgen),
        trayId: tid,
        trigger: trig,
        x: x,
        y: y
    )
}

private func withPackedAppleItems<R>(
    _ items: [MenuItemSpec],
    _ body: (UnsafePointer<NveDmAppleItem>?, Int) throws -> R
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
    // Guarantee non-empty storage so `baseAddress` is always non-nil.
    if bytes.isEmpty { bytes.append(0) }
    return try bytes.withUnsafeBufferPointer { buf in
        let base = buf.baseAddress!
        var packed: [NveDmAppleItem] = []
        packed.reserveCapacity(items.count)
        for (i, item) in items.enumerated() {
            let r = ranges[i]
            packed.append(NveDmAppleItem(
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

private func checkCoreStatus(_ rc: Int32) throws {
    if rc != NVE_DM_APPLE_OK {
        throw DirectError.status(rc)
    }
}

/// Swift 6 `HybridDesktopMenuHost` leaf for `hosts/swiftui-kit` wrapping canonical `NveDesktopMenuAppleCore`.
public final class NveDesktopMenuAppleHost: HybridDesktopMenuHost, @unchecked Sendable {
    private let sinkBox: SwiftSinkBox
    private let core: OpaquePointer?

    public init(
        eventSink: NveDirectEventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil),
        applyToNSApp: Bool = true
    ) {
        let box = SwiftSinkBox(eventSink)
        self.sinkBox = box
        let cbs = NveDmAppleCallbacks(
            ctx: Unmanaged.passUnretained(box).toOpaque(),
            on_menu_action: swiftOnMenuAction,
            on_context_menu_closed: swiftOnContextClosed,
            on_tray_activated: swiftOnTrayActivated
        )
        self.core = nve_dm_apple_host_create(applyToNSApp ? 1 : 0, cbs)
    }

    /// Invalidates the event sink immediately and detaches owned AppKit menus/trays/popups on main.
    public func shutdown() {
        sinkBox.invalidate()
        nve_dm_apple_host_shutdown(core)
    }

    deinit {
        sinkBox.invalidate()
        nve_dm_apple_host_destroy(core)
    }

    public func setEventSink(_ sink: NveDirectEventSink) {
        sinkBox.set(sink)
    }

    public func capabilities(surface: NveSurfaceToken) throws -> DesktopMenuCapabilities {
        _ = surface
        var app: UInt8 = 0
        var win: UInt8 = 0
        var ctx: UInt8 = 0
        var tray: UInt8 = 0
        nve_dm_apple_capabilities(&app, &win, &ctx, &tray)
        return DesktopMenuCapabilities(
            hasAppMenuBar: app != 0,
            hasWindowMenuBar: win != 0,
            hasNativeContextMenu: ctx != 0,
            hasSystemTray: tray != 0
        )
    }

    public func setAppMenu(surface: NveSurfaceToken, items: [MenuItemSpec]) throws {
        _ = surface
        try withPackedAppleItems(items) { ptr, count in
            try checkCoreStatus(nve_dm_apple_set_app_menu(core, ptr, count))
        }
    }

    public func setWindowMenu(surface: NveSurfaceToken, windowId: UInt64, items: [MenuItemSpec]) throws {
        _ = surface
        try withPackedAppleItems(items) { ptr, count in
            try checkCoreStatus(nve_dm_apple_set_window_menu(core, windowId, ptr, count))
        }
    }

    public func updateItem(surface: NveSurfaceToken, patch: MenuItemPatch) throws {
        _ = surface
        let lblBytes: [UInt8] = patch.label.map { Array($0.utf8) } ?? []
        let rc: Int32 = lblBytes.withUnsafeBufferPointer { buf in
            var raw = NveDmApplePatch(
                item_id: patch.itemId,
                has_label: patch.label != nil ? 1 : 0,
                has_enabled: patch.enabled != nil ? 1 : 0,
                has_checked: patch.checked != nil ? 1 : 0,
                enabled: (patch.enabled ?? false) ? 1 : 0,
                checked: (patch.checked ?? false) ? 1 : 0,
                label: buf.baseAddress,
                label_len: buf.count
            )
            return nve_dm_apple_update_item(core, &raw)
        }
        try checkCoreStatus(rc)
    }

    public func showContextMenu(surface: NveSurfaceToken, req: ContextMenuRequest) throws {
        try withPackedAppleItems(req.items) { ptr, count in
            var raw = NveDmAppleContextMenuReq(
                request_id: req.requestId,
                window_id: req.windowId,
                surface_id: surface.surface_id,
                reload_gen: surface.reload_gen,
                x: req.x,
                y: req.y,
                items: ptr,
                item_count: count
            )
            try checkCoreStatus(nve_dm_apple_show_context_menu(core, &raw))
        }
    }

    public func setTrayIcon(surface: NveSurfaceToken, spec: TrayIconSpec) throws {
        _ = surface
        let tipBytes = Array(spec.tooltip.utf8)
        let rc: Int32 = withPackedAppleItems(spec.menuItems) { itemsPtr, itemsCount in
            tipBytes.withUnsafeBufferPointer { tipBuf in
                spec.iconRgba.withUnsafeBufferPointer { rgbaBuf in
                    var raw = NveDmAppleTraySpec(
                        tray_id: spec.trayId,
                        tooltip: tipBuf.baseAddress,
                        tooltip_len: tipBuf.count,
                        icon_width: spec.iconWidth,
                        icon_height: spec.iconHeight,
                        icon_rgba: rgbaBuf.baseAddress,
                        icon_rgba_len: rgbaBuf.count,
                        is_template: spec.isTemplate ? 1 : 0,
                        menu_items: itemsPtr,
                        menu_item_count: itemsCount
                    )
                    return nve_dm_apple_set_tray_icon(core, &raw)
                }
            }
        }
        try checkCoreStatus(rc)
    }

    public func removeTrayIcon(surface: NveSurfaceToken, trayId: UInt32) throws {
        _ = surface
        try checkCoreStatus(nve_dm_apple_remove_tray_icon(core, trayId))
    }

    #if os(macOS)
    /// Test helper: triggers the real AppKit `NSMenuItem` target-action for `itemId`.
    @discardableResult
    public func performItemActionForTesting(itemId: UInt32) -> Bool {
        nve_dm_apple_perform_item_action(core, itemId) != 0
    }

    /// Test helper: inspects a live `NSMenuItem`'s `(title, enabled, checked)`.
    public func inspectItemForTesting(itemId: UInt32) -> (title: String, enabled: Bool, checked: Bool)? {
        var enabled: UInt8 = 0
        var checked: UInt8 = 0
        let titleBox = StringCollector()
        let found = nve_dm_apple_inspect_item(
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
        let found = nve_dm_apple_inspect_item(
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

    /// Test helper: inspects a live tray `NSImage` point size.
    public func inspectTrayImageSizeForTesting(trayId: UInt32) -> (width: Double, height: Double)? {
        var w: Double = 0
        var h: Double = 0
        guard nve_dm_apple_inspect_tray_image_size(core, trayId, &w, &h) != 0 else { return nil }
        return (w, h)
    }

    public func hasTrayIconForTesting(trayId: UInt32) -> Bool {
        nve_dm_apple_has_tray_icon(core, trayId) != 0
    }
    #endif
}
