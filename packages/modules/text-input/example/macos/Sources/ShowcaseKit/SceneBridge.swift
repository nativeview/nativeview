import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI

private func showcaseNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

public let kShowcaseSpansResourceId: UInt32 = 600

/// Per-surface in-memory scene state backing `NvSceneCanvasView` + `NvTextInputOverlayComponent`.
internal final class TextInputSceneState: @unchecked Sendable {
    struct TableBuffer {
        let key: Key64
        let slot: UInt32
        let words: Int
        let sparse: Bool
        var rows: [UInt32] = []
        var owners: [UInt32] = []
    }

    private let lock = NSLock()
    private var rows: [NvNodeRow] = [NvNodeRow()]
    private var rects: [NvLayoutRect] = [NvLayoutRect()]
    private var textSlab: [UInt8] = []
    private var children: [UInt32] = []
    private var tables: [TableBuffer] = []
    private var frameId: UInt64 = 0
    private var generation: UInt32 = 0
    private var publishedSnapshot: PublishedTextInputSnapshot?
    private var borrowedSnapshotsByThread: [UInt: [PublishedTextInputSnapshot]] = [:]
    private var activeBorrowCount: Int = 0
    private var currentInputNodeId: NodeId = .null
    private var currentConfig = TextInputShowcaseConfig()
    private var currentStageSize = CGSize(width: 520, height: 132)
    private var onDispatchedEvents: (@Sendable ([NativeViewSwiftUI.NvEvent]) -> Void)?

    private static func currentThreadKey() -> UInt { UInt(bitPattern: pthread_self()) }

    internal var activeBorrowCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return activeBorrowCount
    }

    internal var inputNodeId: NodeId {
        lock.lock()
        defer { lock.unlock() }
        return currentInputNodeId
    }

    internal var currentValue: String {
        lock.lock()
        defer { lock.unlock() }
        return currentConfig.value
    }

    func setEventObserver(_ observer: (@Sendable ([NativeViewSwiftUI.NvEvent]) -> Void)?) {
        lock.lock()
        onDispatchedEvents = observer
        lock.unlock()
    }

    func rebuild(config: TextInputShowcaseConfig, stageSize: CGSize) -> NodeId {
        lock.lock()
        defer { lock.unlock() }
        return rebuildLocked(config: config, stageSize: stageSize)
    }

    private func rebuildLocked(config: TextInputShowcaseConfig, stageSize: CGSize) -> NodeId {

        currentConfig = config
        currentStageSize = stageSize

        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        textSlab = []
        children = []
        tables = []

        generation &+= 1
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let width = max(120.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : 520.0)
        let fieldHeight: CGFloat = config.effectiveMultiline ? 116.0 : 44.0
        let height = max(fieldHeight, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : fieldHeight)

        let root = addNode(parent: .null, rect: CGRect(x: 0, y: 0, width: width, height: height))
        let input = addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: fieldHeight))
        setChildren(root, [input])
        currentInputNodeId = input

        let valueSpan = intern(config.value)
        let placeholderSpan = intern(config.placeholder)

        var spansBytes: [UInt8] = []
        var spansResId: UInt32 = 0
        if config.enableSpans {
            let spans = buildShowcaseSpans(for: config.value)
            if !spans.isEmpty {
                spansBytes = NvTextInputSpans.encode(spans)
                spansResId = kShowcaseSpansResourceId
            }
        }

        editTable(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults,
            root
        ) { w in
            Self.put(&w, NvTables.Visual.background, packShowcaseRgba(248, 250, 252))
        }

        editTable(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults,
            input
        ) { w in
            Self.put(&w, NvTables.Visual.background, packShowcaseRgba(255, 255, 255))
            Self.put(&w, NvTables.Visual.borderRadius, Float(8).bitPattern)
            Self.put(&w, NvTables.Visual.borderWidth, Float(1).bitPattern)
            Self.put(&w, NvTables.Visual.borderColor, packShowcaseRgba(148, 163, 184))
        }

        editTable(
            NvTables.Layout.key,
            words: NvTables.Layout.words,
            sparse: !NvTables.Layout.dense,
            defaults: NvTables.Layout.defaults,
            input
        ) { w in
            Self.put(&w, NvTables.Layout.paddingLeft, Float(10).bitPattern & ~3)
            Self.put(&w, NvTables.Layout.paddingTop, Float(8).bitPattern & ~3)
            Self.put(&w, NvTables.Layout.paddingRight, Float(10).bitPattern & ~3)
            Self.put(&w, NvTables.Layout.paddingBottom, Float(8).bitPattern & ~3)
        }

        editTable(
            NvTables.Typography.key,
            words: NvTables.Typography.words,
            sparse: !NvTables.Typography.dense,
            defaults: NvTables.Typography.defaults,
            input
        ) { w in
            Self.put(&w, NvTables.Typography.fontSize, Float(15).bitPattern)
            Self.put(&w, NvTables.Typography.color, packShowcaseRgba(15, 23, 42))
            if NvTables.Typography.fontSize.explicitBit != 0xFF {
                w[0] |= UInt32(1) << UInt32(NvTables.Typography.fontSize.explicitBit)
            }
            if NvTables.Typography.color.explicitBit != 0xFF {
                w[0] |= UInt32(1) << UInt32(NvTables.Typography.color.explicitBit)
            }
        }

        editTable(
            NvTextInputTables.TextInput.key,
            words: NvTextInputTables.TextInput.words,
            sparse: !NvTextInputTables.TextInput.dense,
            defaults: NvTextInputTables.TextInput.defaults,
            input,
            primary: true
        ) { w in
            w[Int(NvTextInputTables.TextInput.eventsWord)] =
                NvTextInputTables.TextInput.Listeners.change | NvTextInputTables.TextInput.Listeners.submit
            Self.putStr(&w, NvTextInputTables.TextInput.value, valueSpan)
            Self.putStr(&w, NvTextInputTables.TextInput.placeholder, placeholderSpan)
            Self.put(&w, NvTextInputTables.TextInput.multiline, config.multiline ? 1 : 0)
            Self.put(&w, NvTextInputTables.TextInput.secure, config.secure ? 1 : 0)
            Self.put(&w, NvTextInputTables.TextInput.readOnly, config.readOnly ? 1 : 0)
            Self.put(&w, NvTextInputTables.TextInput.inputKind, config.inputKind.rawValue)
            Self.put(&w, NvTextInputTables.TextInput.inputMode, config.inputMode.rawValue)
            if let af = config.autofill {
                Self.put(&w, NvTextInputTables.TextInput.autofill, af.rawValue)
            }
            Self.put(&w, NvTextInputTables.TextInput.valueGen, config.valueGen)
            Self.put(&w, NvTextInputTables.TextInput.spans, spansResId)
        }

        let dirtyResources: [UInt32] = spansResId != 0 ? [kShowcaseSpansResourceId] : []
        publishedSnapshot = PublishedTextInputSnapshot(
            frameId: frameId,
            rows: rows,
            rects: rects,
            textSlab: textSlab,
            children: children,
            tables: tables,
            spansBytes: spansBytes,
            dirtyResources: dirtyResources
        )
        return input
    }

    func handleDispatch(events: [NativeViewSwiftUI.NvEvent]) -> Bool {
        lock.lock()
        let observer = onDispatchedEvents
        let inputId = currentInputNodeId
        var nextConfig = currentConfig
        let size = currentStageSize
        var changed = false
        for ev in events {
            guard ev.nodeId == inputId.raw else { continue }
            if case let .tableText(table, eventId, text) = ev.payload,
               table == NvTextInputTables.TextInput.key,
               eventId == NvTextInputTables.TextInput.Event.change.rawValue
            {
                nextConfig.value = text
                changed = true
            }
        }
        if changed {
            _ = rebuildLocked(config: nextConfig, stageSize: size)
        }
        lock.unlock()

        observer?(events)
        return changed
    }

    func lookupResource(_ id: UInt32) -> (kind: UInt64, ptr: UnsafePointer<UInt8>, len: Int)? {
        lock.lock()
        defer { lock.unlock() }
        let snap = borrowedSnapshotsByThread[Self.currentThreadKey()]?.last ?? publishedSnapshot
        guard id == kShowcaseSpansResourceId,
              let snap,
              let ptr = snap.spansPtr,
              snap.spansLen > 0
        else { return nil }
        return (NvTextInputTables.TextInput.spansResourceKind.value, ptr, snap.spansLen)
    }

    func acquireScene() -> NvSceneView {
        lock.lock()
        defer { lock.unlock() }
        guard let snapshot = publishedSnapshot else { return NvSceneView() }
        let key = Self.currentThreadKey()
        borrowedSnapshotsByThread[key, default: []].append(snapshot)
        activeBorrowCount += 1
        return snapshot.view
    }

    func releaseScene() -> Int32 {
        lock.lock()
        defer { lock.unlock() }
        let key = Self.currentThreadKey()
        guard var stack = borrowedSnapshotsByThread[key], !stack.isEmpty else {
            return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        }
        stack.removeLast()
        if stack.isEmpty {
            borrowedSnapshotsByThread.removeValue(forKey: key)
        } else {
            borrowedSnapshotsByThread[key] = stack
        }
        activeBorrowCount -= 1
        return 0
    }

    private func addNode(parent: NodeId, rect: CGRect) -> NodeId {
        var row = NvNodeRow()
        row.parent = parent.raw
        row.primary_slot = 0xFF
        row.flags = 1
        rows.append(row)
        rects.append(NvLayoutRect(
            x: Float(rect.minX),
            y: Float(rect.minY),
            width: Float(rect.width),
            height: Float(rect.height)
        ))
        return NodeId(index: UInt32(rows.count - 1), generation: 0)
    }

    private func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    private func intern(_ text: String) -> StrSpan {
        guard !text.isEmpty else { return StrSpan(offset: 0, len: 0) }
        let offset = UInt32(textSlab.count)
        let bytes = Array(text.utf8)
        textSlab.append(contentsOf: bytes)
        return StrSpan(offset: offset, len: UInt32(bytes.count))
    }

    private func editTable(
        _ key: Key64,
        words: Int,
        sparse: Bool,
        defaults: [UInt32],
        _ id: NodeId,
        primary: Bool = false,
        _ fill: (inout [UInt32]) -> Void
    ) {
        let ti: Int
        if let existing = tables.firstIndex(where: { $0.key == key }) {
            ti = existing
        } else {
            ti = tables.count
            tables.append(TableBuffer(key: key, slot: UInt32(ti), words: words, sparse: sparse))
        }
        let slot = tables[ti].slot
        let bit = UInt32(1) << (slot & 31)
        switch slot >> 5 {
        case 0: rows[id.index].table_set.0 |= bit
        case 1: rows[id.index].table_set.1 |= bit
        case 2: rows[id.index].table_set.2 |= bit
        default: rows[id.index].table_set.3 |= bit
        }
        if primary { rows[id.index].primary_slot = UInt8(slot) }
        var row = defaults
        fill(&row)
        if sparse {
            if let existing = tables[ti].owners.firstIndex(of: id.raw) {
                tables[ti].rows.replaceSubrange(existing * words ..< (existing + 1) * words, with: row)
            } else {
                tables[ti].owners.append(id.raw)
                tables[ti].rows.append(contentsOf: row)
            }
        } else {
            let need = (id.index + 1) * words
            if tables[ti].rows.count < need {
                tables[ti].rows.append(contentsOf: repeatElement(0, count: need - tables[ti].rows.count))
            }
            tables[ti].rows.replaceSubrange(id.index * words ..< (id.index + 1) * words, with: row)
        }
    }

    private static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: UInt32) {
        let mask: UInt32 = f.bits >= 32 ? .max : ((1 << UInt32(f.bits)) - 1) << UInt32(f.shift)
        let enc: UInt32
        switch f.opt {
        case .required, .zeroNiche: enc = v
        case .plusOne: enc = v &+ 1
        case .bit0Present: enc = (v << 1) | 1
        case .tagXor: enc = v ^ (f.kind == .length ? 0b11 : 0xC000)
        case .wideBit:
            row[Int(f.valWord)] = v
            enc = 1
        }
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((enc << UInt32(f.shift)) & mask)
    }

    private static func putStr(_ row: inout [UInt32], _ f: FieldSpec, _ span: StrSpan) {
        row[Int(f.word)] = span.offset
        row[Int(f.word) + 1] = span.len
    }
}

private final class TextInputRuntimeRegistry: @unchecked Sendable {
    static let shared = TextInputRuntimeRegistry()

    private let lock = NSLock()
    private var nextSurfaceId: UInt32 = 1200
    private var states: [UInt32: TextInputSceneState] = [:]

    func allocate() -> (surfaceId: UInt32, state: TextInputSceneState) {
        lock.lock()
        defer { lock.unlock() }
        if nextSurfaceId == 0 { nextSurfaceId = 1 }
        let id = nextSurfaceId
        nextSurfaceId &+= 1
        if nextSurfaceId == 0 { nextSurfaceId = 1 }
        let state = TextInputSceneState()
        states[id] = state
        return (id, state)
    }

    func state(forSurface surfaceId: UInt32) -> TextInputSceneState? {
        lock.lock()
        defer { lock.unlock() }
        return states[surfaceId]
    }

    func remove(surfaceId: UInt32) {
        lock.lock()
        states.removeValue(forKey: surfaceId)
        lock.unlock()
    }

    @MainActor
    static let runtimeApi: UnsafePointer<NvRuntimeApi> = {
        var a = NvRuntimeApi()
        a.abi_version = NV_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NvRuntimeApi>.size)
        a.schema_hash = NV_RUNTIME_SCHEMA_HASH
        a.create = { cfg in UnsafeMutableRawPointer(bitPattern: max(1, Int(cfg?.pointee.surface_id ?? 0))) }
        a.destroy = { handle in
            if let handle {
                TextInputRuntimeRegistry.shared.remove(surfaceId: UInt32(UInt(bitPattern: handle)))
            }
        }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nv02 = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.dispatch_events = { handle, batch, ch in
            ch?.pointee = 0
            guard let handle,
                  let state = TextInputRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))),
                  let reader = try? EventBatchReader.validate(batch: batch)
            else { return 0 }
            let events = reader.decodeEvents()
            if state.handleDispatch(events: events) {
                ch?.pointee = 1
            }
            return 0
        }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scene_acquire = { handle, out in
            guard let handle,
                  let state = TextInputRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            out.pointee = state.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let handle,
                  let state = TextInputRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            return state.releaseScene()
        }
        a.get_metrics = { _, _ in 0 }
        a.pair_connect = { _, _, _ in 0 }
        a.pair_disconnect = { _ in 0 }
        a.pair_is_connected = { _ in 0 }
        a.set_props = { _, _, _, ch in ch?.pointee = 0; return 0 }
        a.drain_emitted_events = { _, out in out?.pointee = NvEventBatch(); return 0 }
        a.apply_hot_patch = { _, _, ch in ch?.pointee = 0; return 0 }
        a.snapshot_state = { _, _ in 0 }
        a.restore_state = { _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.resource_payload = { handle, id, kind, out in
            guard let handle,
                  let state = TextInputRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))),
                  let entry = state.lookupResource(id)
            else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            kind?.pointee = entry.kind
            out?.pointee = NvBufferSlice(ptr: entry.ptr, len: entry.len)
            return 0
        }
        a.load_app_module = { _, _, _ in 0 }
        a.save_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.last_error = { _, _ in 0 }
        a.measure_surface = { _, _, _, _ in 0 }
        a.set_intrinsic_size_invalidated_callback = { _, _, _ in 0 }
        a.save_frame0_file = { _, _, _, _ in 0 }
        a.boot_frame0_file = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.boot_frame0_bytes = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.set_host_callbacks = { _, _ in 0 }
        a.complete_host_request = { _, _, _, _ in 0 }
        a.push_host_event = { _, _, _, _ in 0 }
        a.publish_host_channel = { _, _, _, _ in 0 }
        a.register_host_ops = { _, _, _, _ in 0 }
        a.unregister_host_ops = { _, _, _ in 1 }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in 0 }
        a.direct_surface_token = { _, out in out?.pointee = NvSurfaceToken(surface_id: 1, reload_gen: 1); return 0 }
        a.hit_test_painted = { _, _, _, out in out?.pointee = 0; return 0 }
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4501) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4501) }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        a.focus_traverse = { _, _, _, _, outTarget, outFlags in
            outTarget?.pointee = 0
            outFlags?.pointee = 0
            return 0
        }
        a.dispatch_events_ex = { handle, batch, changed, disposition in
            changed?.pointee = 0
            disposition?.pointee = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
            if let handle,
               let state = TextInputRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))),
               let reader = try? EventBatchReader.validate(batch: batch)
            {
                let events = reader.decodeEvents()
                if state.handleDispatch(events: events) {
                    changed?.pointee = 1
                    disposition?.pointee = UInt32(NV_INPUT_DISPOSITION_CONSUMED)
                }
            }
            return 0
        }
        a.tick_ex = { _, _, _, outOutcome in
            outOutcome?.pointee = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
            return 0
        }
        a.set_gesture_settings = { _, _ in 0 }
        a.set_reduced_motion = { _, _ in 0 }
        a.add_tick_hook = { _, _, _, outId in outId?.pointee = 1; return 0 }
        a.remove_tick_hook = { _, _ in 0 }
        a.set_leaf_measurer = { _, _, _, _ in 0 }
        a.notify_memory_pressure = { _, _, outReport in
            outReport?.pointee = NvMemoryTrimReport()
            return 0
        }
        let ptr = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}

/// Main-actor controller owning one `NvSurfaceController` wired to `NvTextInputOverlayComponent`.
@MainActor
public final class TextInputSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    internal let sceneState: TextInputSceneState
    @Published public private(set) var config: TextInputShowcaseConfig
    @Published public private(set) var changeCount: Int = 0
    @Published public private(set) var submitCount: Int = 0
    @Published public private(set) var lastSubmitted: String = ""
    @Published public private(set) var lastValue: String = ""

    public static func defaultStageSize(for config: TextInputShowcaseConfig) -> CGSize {
        CGSize(width: 520, height: config.effectiveMultiline ? 124 : 52)
    }

    public init(config: TextInputShowcaseConfig = TextInputShowcaseConfig(), stageSize: CGSize? = nil) throws {
        let (surfaceId, state) = TextInputRuntimeRegistry.shared.allocate()
        self.sceneState = state
        self.config = config
        let resolvedSize = stageSize ?? Self.defaultStageSize(for: config)
        _ = state.rebuild(config: config, stageSize: resolvedSize)
        self.lastValue = config.value
        let components = NvSwiftUIComponentRegistry(overlays: [NvTextInputOverlayComponent()])
        do {
            self.controller = try NvSurfaceController(
                surfaceId: surfaceId,
                getInterface: showcaseNoAppInterface,
                runtimeApi: TextInputRuntimeRegistry.runtimeApi,
                components: components
            )
        } catch {
            TextInputRuntimeRegistry.shared.remove(surfaceId: surfaceId)
            throw error
        }
        self.controller.store.sync()
        state.setEventObserver { [weak self] events in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.recordEvents(events)
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.recordEvents(events)
                }
            }
        }
    }

    public func apply(config: TextInputShowcaseConfig, stageSize: CGSize = CGSize(width: 520, height: 132)) {
        self.config = config
        _ = sceneState.rebuild(config: config, stageSize: stageSize)
        lastValue = config.value
        controller.store.sync()
    }

    public func selectPreset(_ preset: FieldPreset, stageSize: CGSize? = nil) {
        var next = config
        next.applyPreset(preset)
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    public func setSecure(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.setSecure(on) }
    }

    public func setMultiline(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.multiline = on }
    }

    public func setReadOnly(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.readOnly = on }
    }

    public func setEnableSpans(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.enableSpans = on }
    }

    public func resetValue(stageSize: CGSize? = nil) {
        var next = config
        next.resetValue()
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    public func clearValue(stageSize: CGSize? = nil) {
        var next = config
        next.clearValue()
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    private func mutatePreservingLiveValue(
        stageSize: CGSize?,
        _ mutate: (inout TextInputShowcaseConfig) -> Void
    ) {
        var next = config
        next.value = sceneState.currentValue
        mutate(&next)
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    public var inputNodeId: NodeId { sceneState.inputNodeId }

    public var activeBorrowCountForTesting: Int { sceneState.activeBorrowCountForTesting }

    private func recordEvents(_ events: [NativeViewSwiftUI.NvEvent]) {
        for ev in events {
            guard case let .tableText(table, eventId, text) = ev.payload,
                  table == NvTextInputTables.TextInput.key
            else { continue }
            if eventId == NvTextInputTables.TextInput.Event.change.rawValue {
                changeCount += 1
                let liveValue = sceneState.currentValue
                lastValue = liveValue
                config.value = liveValue
            } else if eventId == NvTextInputTables.TextInput.Event.submit.rawValue {
                submitCount += 1
                lastSubmitted = text
            }
        }
    }
}
