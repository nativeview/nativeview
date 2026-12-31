import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
@testable import NativeViewWatchOS

private let pageLen = Int(nvRowIndexPageLen)

/// Recording `NvRuntimeApi` double serving a `SceneBuilder` scene (single global instance: C
/// function pointers cannot capture).
final class MockRuntime: @unchecked Sendable {
    static let shared = MockRuntime()
    static let handle = UnsafeMutableRawPointer(bitPattern: 0x1000)!
    static let moduleHandle = UnsafeMutableRawPointer(bitPattern: 0x2000)!

    var scene = SceneBuilder()
    var scenesBySurface: [UInt32: SceneBuilder] = [:]
    var frameId: UInt64 = 1
    var removed: [UInt32] = []
    var dirty: [UInt32] = []
    var schema = NV_RUNTIME_SCHEMA_HASH
    var tickChanged = true {
        didSet { tickExOutcome.changed = tickChanged ? 1 : 0 }
    }
    var failNextWith: Int32?
    var lastError = ""
    var hitResult: UInt32 = 0
    /// Status `hit_test_painted` returns (`0`: OK).
    var paintedHitStatus: Int32 = 0
    var scroll: [UInt32: (Float, Float)] = [:]
    var resources: [UInt32: [UInt8]] = [:]
    var resourceKinds: [UInt32: UInt64] = [:]
    var sceneEpoch: UInt32 = 0
    var dirtyResources: [UInt32] = []
    var state: [UInt8] = []
    var emitted = EventBatchBuilder()

    var creates = 0, destroys = 0, acquires = 0, releases = 0, ticks = 0, attaches = 0, detaches = 0
    /// `load_app_module` calls: path and `carry_state`.
    var loads: [(String, UInt32)] = []
    var propCounts: [UInt32] = []
    var dispatched: [[BatchEvent]] = []
    var dispatchExChanged: UInt32 = 1
    var dispatchExDisposition: UInt32 = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
    var gestureSettings: NvGestureSettings?
    var gestureSettingsCalls = 0
    var tickExCalls: [(Float, UInt64)] = []
    var tickExOutcome = NvTickOutcome(changed: 1, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
    var viewports: [(Float, Float, Float)] = []
    var pairedUri = ""
    var paired = false
    var restored: [UInt8] = []
    var patches: [Int] = []
    var wake: (NvRuntimeWakeFn?, UnsafeMutableRawPointer?) = (nil, nil)
    var intrinsicSize: (NvRuntimeIntrinsicSizeInvalidatedFn?, UnsafeMutableRawPointer?) = (nil, nil)
    var measurer: (NvRuntimeMeasureParagraphFn?, NvRuntimeHitTestParagraphFn?, UnsafeMutableRawPointer?) = (nil, nil, nil)
    var measuredConstraints: [(NvSizeConstraints, UInt32)] = []
    var frame0Saves: [(String, UInt64, UInt64)] = []
    var frame0FileBoots: [(String, UInt64, UInt64)] = []
    var frame0BytesBoots: [(Int, UInt64, UInt64)] = []
    var frame0DefaultStatus: Int32 = Int32(NV_RUNTIME_NOT_FOUND.rawValue)
    var hostCallbackSets: [Bool] = []
    var completedRequests: [(UInt64, Int32, [UInt8])] = []
    var pushedEvents: [(UInt32, UInt32, [UInt8])] = []
    var publishedChannels: [(UInt32, UInt32, [UInt8])] = []
    var intrinsicInvalidated: (NvRuntimeIntrinsicSizeInvalidatedFn?, UnsafeMutableRawPointer?) = (nil, nil)
    var intrinsicInvalidatedSetCount = 0
    var intrinsicInvalidatedClearCount = 0
    var measureCalls: [(constraints: NvSizeConstraints, flags: UInt32)] = []
    var measureHandler: ((NvSizeConstraints, UInt32) -> NvSurfaceMeasure)?
    var focusTraverseCalls: [(current: UInt32, direction: UInt8, flags: UInt32)] = []
    var focusTraverseHandler: ((UInt32, UInt8, UInt32) -> (UInt32, UInt32))?
    var failCallbackClearWith: Int32?
    var onDispatchEvents: (([BatchEvent]) -> Void)?
    var resourcePayloadCalls = 0
    var registeredInterfaces: [UInt32] = []
    var unregisteredInterfaces: [UInt32] = []
    var memoryPressureCalls: [UInt8] = []
    var memoryPressureReport = NvMemoryTrimReport(participants_notified: 1, _pad: 0, bytes_freed: 1024, entries_evicted: 2)

    private var pinned: [UnsafeMutableRawPointer] = []
    /// Keeps published `SceneFactsTable` instances alive across nested `withScene` borrows until `reset()`.
    private var pinnedFacts: [SceneFactsTable<NvSceneFact>] = []
    private var view = NvSceneView()
    /// Scene facts of `view` (kept alive with it).
    private var facts = SceneFactsTable<NvSceneFact>(nodeCapacity: 0) { NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3) }
    private var tableViews: [NvTableView] = []

    func reset() {
        let fresh = MockRuntime()
        scene = fresh.scene
        scenesBySurface = [:]
        frameId = 1; removed = []; dirty = []; schema = NV_RUNTIME_SCHEMA_HASH; tickChanged = true
        failNextWith = nil; lastError = ""; hitResult = 0; paintedHitStatus = 0; scroll = [:]; resources = [:]; resourceKinds = [:]; sceneEpoch = 0; dirtyResources = []
        state = []; emitted = EventBatchBuilder()
        creates = 0; destroys = 0; acquires = 0; releases = 0; ticks = 0; attaches = 0; detaches = 0; loads = []
        propCounts = []; dispatched = []; tickExCalls = []
        gestureSettings = nil; gestureSettingsCalls = 0
        dispatchExChanged = 1; dispatchExDisposition = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
        tickExOutcome = NvTickOutcome(changed: 1, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
        viewports = []; pairedUri = ""; paired = false; restored = []; patches = []
        wake = (nil, nil); intrinsicSize = (nil, nil); measurer = (nil, nil, nil)
        measuredConstraints = []; frame0Saves = []; frame0FileBoots = []; frame0BytesBoots = []
        frame0DefaultStatus = Int32(NV_RUNTIME_NOT_FOUND.rawValue)
        hostCallbackSets = []; completedRequests = []; pushedEvents = []; publishedChannels = []
        intrinsicInvalidated = (nil, nil); intrinsicInvalidatedSetCount = 0; intrinsicInvalidatedClearCount = 0
        measureCalls = []; measureHandler = nil
        focusTraverseCalls = []; focusTraverseHandler = nil
        failCallbackClearWith = nil; onDispatchEvents = nil; resourcePayloadCalls = 0
        registeredInterfaces = []; unregisteredInterfaces = []
        memoryPressureCalls = []
        memoryPressureReport = NvMemoryTrimReport(participants_notified: 1, _pad: 0, bytes_freed: 1024, entries_evicted: 2)
        pinnedFacts = []
    }

    fileprivate func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
        guard !values.isEmpty else { return nil }
        let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
        p.initialize(from: values, count: values.count)
        pinned.append(UnsafeMutableRawPointer(p))
        return UnsafePointer(p)
    }

    fileprivate func publish(_ target: SceneBuilder? = nil) -> NvSceneView {
        let active = target ?? scene
        tableViews = active.tables.map { t in
            let (dir, pages) = active.rowIndex(t)
            return NvTableView(
                key_lo: t.key.lo, key_hi: t.key.hi, slot: t.slot, words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words), dirty_count: 0, detached_count: 0,
                row_index_dir_len: UInt32(dir.count), row_index_page_count: UInt32(pages.count / pageLen), _pad0: 0,
                rows: pin(t.rows), owners: pin(t.owners), dirty_owners: nil, detached_owners: nil,
                row_index_dir: pin(dir), row_index_pages: pin(pages))
        }
        // Like the runtime: every scroll container's offset, sorted by node id.
        let scrollOffsets = scroll.keys.sorted().map { NvScrollOffset(node_id: $0, x: scroll[$0]!.0, y: scroll[$0]!.1) }
        facts = SceneFactsTable(nodeCapacity: active.rows.count) { NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3) }
        pinnedFacts.append(facts)
        for (slot, state) in active.topLayerStates().enumerated() { facts.topLayerStates[slot] = state }
        for (slot, kind) in active.boxKinds { facts.boxKinds[slot] = kind }
        (facts.topmostModal, facts.closeTarget) = active.topLayerFacts()
        for id in active.focusable { facts.focusable[NodeId(raw: id).index] = 1 }
        // Field by field (unset fields stay zero / nil): the memberwise initializer of the whole
        // view is too large for the type checker.
        var v = NvSceneView()
        v.schema_hash = schema; v.frame_id = frameId; v.node_capacity = UInt32(active.rows.count)
        v.dirty_count = UInt32(dirty.count); v.removed_count = UInt32(removed.count)
        v.text_slab_len = UInt32(active.text.count); v.children_slab_len = UInt32(active.children.count)
        v.table_count = UInt32(tableViews.count); v.scroll_count = UInt32(scrollOffsets.count)
        v.scene_epoch = sceneEpoch; v.dirty_resource_count = UInt32(dirtyResources.count)
        v.paragraph_count = UInt32(active.paragraphs.count)
        v.paragraph_run_count = UInt32(active.paragraphRuns.count)
        v.paragraph_text_len = UInt32(active.paragraphText.count)
        v.overlay_count = UInt32(active.overlays.count)
        v.rows = pin(active.rows); v.rects = pin(active.rects)
        v.text_slab = pin(active.text); v.children_slab = pin(active.children); v.dirty_indices = pin(dirty)
        v.removed_ids = pin(removed); v.tables = pin(tableViews); v.scroll_offsets = pin(scrollOffsets)
        v.dirty_resources = pin(dirtyResources)
        v.node_to_paragraph = active.paragraphs.isEmpty ? nil : pin(active.nodeToParagraph)
        v.paragraphs = pin(active.paragraphs)
        v.paragraph_runs = pin(active.paragraphRuns)
        v.paragraph_text = pin(active.paragraphText)
        v.overlays = pin(active.overlays); v.facts = UnsafePointer(facts.entries.baseAddress); v.fact_count = facts.count
        view = v
        return view
    }

    fileprivate func status() -> Int32 {
        guard let code = failNextWith else { return 0 }
        failNextWith = nil
        return code
    }

    fileprivate func drain() -> NvEventBatch {
        let current = emitted
        emitted = EventBatchBuilder()
        guard !current.isEmpty else {
            return NvEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 0)
        }
        let words: [UInt64] = current.withRecordWords { Array($0) }
        let recPtr = pin(words).map { UnsafeRawPointer($0).assumingMemoryBound(to: CNvAbi.NvEvent.self) }
        let bytesPtr = pin(current.bytes)
        return NvEventBatch(
            events: recPtr,
            bytes: bytesPtr,
            event_count: UInt32(current.count),
            bytes_len: UInt32(current.bytes.count)
        )
    }

    /// Fires the installed paragraph measurer like runtime layout would.
    func measureText(_ s: String, size: Float, weight: UInt16, maxWidth: Float, family: String = "") -> (width: Float, height: Float)? {
        guard let fn = measurer.0 else { return nil }
        var s = s, family = family
        var w: Float = -1, h: Float = -1
        family.withUTF8 { f in
            s.withUTF8 { tb in
                var run = NvTextRun.sized(textLen: UInt32(tb.count), size: size, weight: weight)
                run.font_family_off = 0
                run.font_family_len = UInt32(f.count)
                run.line_height_unit = UInt8(NV_LINE_HEIGHT_AUTO)
                withUnsafePointer(to: &run) { runPtr in
                    var pv = NvTextParagraphView()
                    pv.text = NvStrSlice(ptr: tb.baseAddress, len: tb.count)
                    pv.runs = runPtr
                    pv.run_count = 1
                    pv.font_families_slab = NvStrSlice(ptr: f.baseAddress, len: f.count)
                    fn(measurer.2, &pv, maxWidth, &w, &h)
                }
            }
        }
        return (w, h)
    }

    static let api: UnsafePointer<NvRuntimeApi> = {
        var a = NvRuntimeApi()
        a.abi_version = NV_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NvRuntimeApi>.size)
        a.schema_hash = NV_RUNTIME_SCHEMA_HASH
        a.create = { cfg in
            MockRuntime.shared.creates += 1
            let sid = cfg?.pointee.surface_id ?? 1
            return UnsafeMutableRawPointer(bitPattern: 0x1000 + Int(sid))
        }
        a.destroy = { _ in MockRuntime.shared.destroys += 1 }
        a.set_wake_callback = { _, cb, ctx in
            let m = MockRuntime.shared
            let st = (cb == nil ? m.failCallbackClearWith : nil) ?? m.status()
            if st == 0 { m.wake = (cb, ctx) }
            return st
        }
        a.set_viewport = { _, w, h, s in MockRuntime.shared.viewports.append((w, h, s)); return 0 }
        a.attach_app_interface = { _, fn in
            if fn == nil { MockRuntime.shared.detaches += 1 } else { MockRuntime.shared.attaches += 1 }
            return MockRuntime.shared.status()
        }
        a.submit_nv02 = { _, _ in 0 }
        a.tick = { _, _, changed in
            let m = MockRuntime.shared
            m.ticks += 1
            changed?.pointee = m.tickChanged ? 1 : 0
            return m.status()
        }
        a.dispatch_events = { _, batch, changed in
            let decoded = (try? EventBatchBuilder.copy(from: batch)).map { Array($0.events) } ?? []
            MockRuntime.shared.dispatched.append(decoded)
            MockRuntime.shared.onDispatchEvents?(decoded)
            changed?.pointee = 1
            return 0
        }
        a.hit_test = { _, _, _, out in out?.pointee = MockRuntime.shared.hitResult; return 0 }
        a.scroll_by = { _, node, dx, dy, ox, oy in
            let m = MockRuntime.shared
            let cur = m.scroll[node] ?? (0, 0)
            let next = (max(0, cur.0 + dx), max(0, cur.1 + dy))
            m.scroll[node] = next
            ox?.pointee = next.0
            oy?.pointee = next.1
            return 0
        }
        a.scroll_to = { _, node, x, y, ox, oy in
            let next = (max(0, x), max(0, y))
            MockRuntime.shared.scroll[node] = next
            ox?.pointee = next.0
            oy?.pointee = next.1
            return 0
        }
        a.scene_acquire = { h, out in
            let m = MockRuntime.shared
            m.acquires += 1
            let sid = h.map { UInt32(max(0, Int(bitPattern: $0) - 0x1000)) }
            let target = sid.flatMap { m.scenesBySurface[$0] }
            out?.pointee = m.publish(target)
            return 0
        }
        a.scene_release = { _ in MockRuntime.shared.releases += 1; return 0 }
        a.get_metrics = { _, out in
            var metrics = NvRuntimeMetrics()
            metrics.frame_id = MockRuntime.shared.frameId
            out?.pointee = metrics
            return 0
        }
        a.pair_connect = { _, uri, _ in
            let m = MockRuntime.shared
            m.pairedUri = String(decoding: UnsafeBufferPointer(start: uri.ptr, count: uri.len), as: UTF8.self)
            m.paired = m.failNextWith == nil
            return m.status()
        }
        a.pair_disconnect = { _ in MockRuntime.shared.paired = false; return 0 }
        a.pair_is_connected = { _ in MockRuntime.shared.paired ? 1 : 0 }
        a.set_props = { _, _, count, changed in
            MockRuntime.shared.propCounts.append(count)
            changed?.pointee = 1
            return MockRuntime.shared.status()
        }
        a.drain_emitted_events = { _, out in out?.pointee = MockRuntime.shared.drain(); return 0 }
        a.apply_hot_patch = { _, patch, changed in
            MockRuntime.shared.patches.append(patch.len)
            changed?.pointee = 1
            return 0
        }
        a.snapshot_state = { _, out in
            let m = MockRuntime.shared
            out?.pointee = m.state.withUnsafeBufferPointer { NvBufferSlice(ptr: $0.baseAddress, len: $0.count) }
            return 0
        }
        a.restore_state = { _, s in
            MockRuntime.shared.restored = Array(UnsafeBufferPointer(start: s.ptr, count: s.len))
            return 0
        }
        a.set_paragraph_measurer = { _, cb, ht, ctx in
            let m = MockRuntime.shared
            let st = (cb == nil ? m.failCallbackClearWith : nil) ?? m.status()
            if st == 0 { m.measurer = (cb, ht, ctx) }
            return st
        }
        a.resource_payload = { _, id, kind, out in
            let m = MockRuntime.shared
            m.resourcePayloadCalls += 1
            guard m.acquires > m.releases else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            guard let bytes = m.resources[id] else { return Int32(NvRuntimeError.notFound) }
            kind?.pointee = m.resourceKinds[id] ?? 0
            out?.pointee = NvBufferSlice(ptr: m.pin(bytes), len: bytes.count)
            return 0
        }
        a.load_app_module = { _, path, carry in
            let m = MockRuntime.shared
            m.loads.append((String(decoding: UnsafeBufferPointer(start: path.ptr, count: path.len), as: UTF8.self), carry))
            return m.status()
        }
        a.save_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.set_compositor_anim_caps = { _, _ in 0 }
        a.last_error = { out, cap in
            let msg = Array(MockRuntime.shared.lastError.utf8)
            if let out, cap > 0 {
                let n = min(cap - 1, msg.count)
                msg.withUnsafeBufferPointer { out.update(from: $0.baseAddress!, count: n) }
                out[n] = 0
            }
            return msg.count
        }
        a.measure_surface = { _, constraintsPtr, flags, out in
            let m = MockRuntime.shared
            let c = constraintsPtr?.pointee ?? NvSizeConstraints(min_w: 0, min_h: 0, max_w: .infinity, max_h: .infinity)
            if let constraintsPtr { m.measuredConstraints.append((constraintsPtr.pointee, flags)) }
            m.measureCalls.append((c, flags))
            let st = m.status()
            guard st == 0 else { return st }
            if let handler = m.measureHandler {
                out?.pointee = handler(c, flags)
            } else if m.scene.rects.count > NodeId.root.index {
                let root = m.scene.rects[NodeId.root.index]
                let ideal = (flags & UInt32(NV_MEASURE_FLAG_IDEAL)) != 0
                let w = ideal ? root.width : min(max(root.width, c.min_w), c.max_w)
                let h = ideal ? root.height : min(max(root.height, c.min_h), c.max_h)
                out?.pointee = NvSurfaceMeasure(width: w, height: h, first_baseline: .nan, last_baseline: .nan)
            } else {
                out?.pointee = NvSurfaceMeasure(width: 120, height: 40, first_baseline: 28, last_baseline: 36)
            }
            return 0
        }
        a.set_intrinsic_size_invalidated_callback = { _, cb, ctx in
            let m = MockRuntime.shared
            let st = (cb == nil ? m.failCallbackClearWith : nil) ?? m.status()
            if st == 0 {
                m.intrinsicSize = (cb, ctx)
                m.intrinsicInvalidated = (cb, ctx)
                if cb == nil {
                    m.intrinsicInvalidatedClearCount += 1
                } else {
                    m.intrinsicInvalidatedSetCount += 1
                }
            }
            return st
        }
        a.save_frame0_file = { _, path, buildId, envHash in
            let m = MockRuntime.shared
            let s = path.ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: path.len), as: UTF8.self) } ?? ""
            m.frame0Saves.append((s, buildId, envHash))
            return m.status()
        }
        a.boot_frame0_file = { _, path, buildId, envHash in
            let m = MockRuntime.shared
            let s = path.ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: path.len), as: UTF8.self) } ?? ""
            m.frame0FileBoots.append((s, buildId, envHash))
            return m.failNextWith != nil ? m.status() : m.frame0DefaultStatus
        }
        a.boot_frame0_bytes = { _, buf, buildId, envHash in
            let m = MockRuntime.shared
            m.frame0BytesBoots.append((buf.len, buildId, envHash))
            return m.failNextWith != nil ? m.status() : m.frame0DefaultStatus
        }
        a.set_host_callbacks = { _, cb in
            let m = MockRuntime.shared
            m.hostCallbackSets.append(cb != nil)
            return m.status()
        }
        a.complete_host_request = { _, reqId, status, payload in
            let m = MockRuntime.shared
            let bytes = payload.ptr.map { Array(UnsafeBufferPointer(start: $0, count: payload.len)) } ?? []
            m.completedRequests.append((reqId, status, bytes))
            return m.status()
        }
        a.push_host_event = { _, serviceId, eventId, payload in
            let m = MockRuntime.shared
            let bytes = payload.ptr.map { Array(UnsafeBufferPointer(start: $0, count: payload.len)) } ?? []
            m.pushedEvents.append((serviceId, eventId, bytes))
            return m.status()
        }
        a.publish_host_channel = { _, channelId, flags, payload in
            let m = MockRuntime.shared
            let bytes = payload.ptr.map { Array(UnsafeBufferPointer(start: $0, count: payload.len)) } ?? []
            m.publishedChannels.append((channelId, flags, bytes))
            return m.status()
        }
        a.register_host_ops = { ifaceId, _, _, _ in
            MockRuntime.shared.registeredInterfaces.append(ifaceId)
            return Int32(NV_MOD_OK.rawValue)
        }
        a.unregister_host_ops = { ifaceId, _, _ in
            MockRuntime.shared.unregisteredInterfaces.append(ifaceId)
            return 1
        }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in Int32(NV_MOD_OK.rawValue) }
        a.direct_surface_token = { _, outToken in
            guard let outToken else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            outToken.pointee = NvSurfaceToken(surface_id: 1, reload_gen: 1)
            return Int32(NV_RUNTIME_OK.rawValue)
        }
        a.hit_test_painted = { _, _, _, out in
            out?.pointee = MockRuntime.shared.hitResult
            return MockRuntime.shared.paintedHitStatus
        }
        a.module_load = { path in
            guard path.ptr != nil, path.len > 0 else { return nil }
            return MockRuntime.moduleHandle
        }
        a.module_from_interface = { fn in
            guard fn != nil else { return nil }
            return MockRuntime.moduleHandle
        }
        a.module_destroy = { _ in }
        a.attach_module = { _, module, _, _ in
            guard module != nil else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            MockRuntime.shared.attaches += 1
            return MockRuntime.shared.status()
        }
        a.module_reload = { module, path, _, _ in
            guard module != nil, path.ptr != nil, path.len > 0 else {
                return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
            }
            return MockRuntime.shared.status()
        }
        a.load_app_module_symbol = { _, path, _, carry in
            let m = MockRuntime.shared
            m.loads.append((String(decoding: UnsafeBufferPointer(start: path.ptr, count: path.len), as: UTF8.self), carry))
            return m.status()
        }
        a.focus_traverse = { _, current, direction, flags, outTarget, outFlags in
            let m = MockRuntime.shared
            m.focusTraverseCalls.append((current, direction, flags))
            if let handler = m.focusTraverseHandler {
                let (target, outF) = handler(current, direction, flags)
                outTarget?.pointee = target
                outFlags?.pointee = outF
            } else {
                outTarget?.pointee = 0
                outFlags?.pointee = 0
            }
            return m.status()
        }
        a.dispatch_events_ex = { _, batch, changed, disposition in
            let m = MockRuntime.shared
            let decoded = (try? EventBatchBuilder.copy(from: batch)).map { Array($0.events) } ?? []
            m.dispatched.append(decoded)
            m.onDispatchEvents?(decoded)
            changed?.pointee = m.dispatchExChanged
            disposition?.pointee = m.dispatchExDisposition
            return m.status()
        }
        a.tick_ex = { _, dt, nowMs, outOutcome in
            let m = MockRuntime.shared
            m.ticks += 1
            m.tickExCalls.append((dt, nowMs))
            outOutcome?.pointee = m.tickExOutcome
            return m.status()
        }
        a.set_gesture_settings = { _, settings in
            let m = MockRuntime.shared
            m.gestureSettingsCalls += 1
            m.gestureSettings = settings?.pointee
            return m.status()
        }
        a.set_reduced_motion = { _, _ in MockRuntime.shared.status() }
        a.add_tick_hook = { _, _, _, outId in outId?.pointee = 1; return MockRuntime.shared.status() }
        a.remove_tick_hook = { _, _ in MockRuntime.shared.status() }
        a.set_leaf_measurer = { _, _, _, _ in MockRuntime.shared.status() }
        a.notify_memory_pressure = { _, level, outReport in
            let m = MockRuntime.shared
            m.memoryPressureCalls.append(level)
            outReport?.pointee = m.memoryPressureReport
            return m.status()
        }
        a.invoke_host_service = { _, _, _, _, _, _, _, outLen, _, _, _ in
            outLen?.pointee = 0
            return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
        }
        a.cancel_host_request = { _, _, _ in 0 }
        a.frame0_key = { _, _ in 0 }
        a.set_host_event_callback = { _, _, _ in MockRuntime.shared.status() }
        a.set_paragraph_placeholder_measurer = { _, _, _ in MockRuntime.shared.status() }
        let p = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        p.initialize(to: a)
        return UnsafePointer(p)
    }()
}

/// Runs the main run loop until `done()` is true, for work a framework schedules at a time of its
/// own choosing. Gives up after ten seconds; the caller asserts the outcome.
@MainActor
func runMainLoop(until done: () -> Bool) {
    let deadline = Date().addingTimeInterval(10)
    while !done() && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
    }
}
