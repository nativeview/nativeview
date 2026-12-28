/// `dart:ffi` layout locks of the runtime scene ABI (sizes and field offsets mirror the Rust
/// `offset_of!` asserts) and untrusted `NvSceneView` ingress: every malformed view a
/// runtime could publish is rejected with a [SceneException] before any slab is viewed.
library;

import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'check.dart';

final int _ptr = ffi.sizeOf<ffi.Pointer<ffi.Void>>();

/// Byte offset of the field [write] stores [probe] into (found by scanning the zeroed struct).
int _offsetOf<T extends ffi.Struct>(int size, void Function(ffi.Pointer<T> p) write, int probeWidth) {
  final p = NativeHeap.zeroed<T>(size);
  try {
    write(p);
    final bytes = p.cast<ffi.Uint8>().asTypedList(size);
    final at = bytes.indexWhere((b) => b != 0);
    return at < 0 ? -1 : at - (at % probeWidth);
  } finally {
    NativeHeap.free(p);
  }
}

void runRuntimeIngress(Check c) {
  // ---- layout locks ---------------------------------------------------------------------------
  c.eq(ffi.sizeOf<NvNodeRow>(), nvNodeRowSize, 'NvNodeRow size');
  c.eq(nvNodeRowSize, nodeRowWords * 4, 'node row words');
  c.eq(ffi.sizeOf<NvLayoutRect>(), nvLayoutRectSize, 'NvLayoutRect size');
  c.eq(nvLayoutRectSize, layoutRectFloats * 4, 'layout rect floats');
  c.eq(nvLayoutRectSize, 16, 'NvLayoutRect is 16 bytes');
  c.eq(nvNodeRowSize, 32, 'NvNodeRow is 32 bytes');
  c.eq(scrollOffsetWords * 4, 12, 'NvScrollOffset is 12 bytes');
  c.eq(ffi.sizeOf<NvScrollOffset>(), scrollOffsetWords * 4, 'NvScrollOffset size');
  c.eq(ffi.sizeOf<NvTableView>(), 40 + 6 * _ptr, 'NvTableView size (88 on 64-bit, 64 on 32-bit)');
  c.eq(ffi.sizeOf<RawEventBytes>(), 8, 'RawEventBytes size');
  c.eq(ffi.sizeOf<NvEvent>(), nvEventSize, 'NvEvent size (64 bytes)');
  c.eq(ffi.sizeOf<NvEventBatch>(), 2 * _ptr + 8, 'NvEventBatch size (24 on 64-bit, 16 on 32-bit)');
  int evOffset(void Function(NvEvent e) write, [int width = 4]) =>
      _offsetOf<NvEvent>(nvEventSize, (p) => write(p.ref), width);
  c.eq(evOffset((e) => e.timestamp = 1, 8), NvEventLayout.timestamp, 'NvEvent.timestamp @0');
  c.eq(evOffset((e) => e.table = 1, 8), NvEventLayout.table, 'NvEvent.table @8');
  c.eq(evOffset((e) => e.surface = 1), NvEventLayout.surface, 'NvEvent.surface @16');
  c.eq(evOffset((e) => e.node = 1), NvEventLayout.node, 'NvEvent.node @20');
  c.eq(evOffset((e) => e.event = 1), NvEventLayout.event, 'NvEvent.event @24');
  c.eq(evOffset((e) => e.flags = 1), NvEventLayout.flags, 'NvEvent.flags @28');
  c.eq(evOffset((e) => e.payload[0] = 1), NvEventLayout.payload, 'NvEvent.payload @32');
  c.eq(evOffset((e) => e.bytes.offset = 1), NvEventLayout.bytes, 'NvEvent.bytes @56');
  final batchSize = ffi.sizeOf<NvEventBatch>();
  int batchOffset(void Function(NvEventBatch b) write, [int width = 4]) =>
      _offsetOf<NvEventBatch>(batchSize, (p) => write(p.ref), width);
  c.eq(batchOffset((b) => b.events = ffi.Pointer.fromAddress(0x10), _ptr), 0, 'NvEventBatch.events @0');
  c.eq(batchOffset((b) => b.bytes = ffi.Pointer.fromAddress(0x10), _ptr), _ptr, 'NvEventBatch.bytes');
  c.eq(batchOffset((b) => b.eventCount = 1), 2 * _ptr, 'NvEventBatch.eventCount');
  c.eq(batchOffset((b) => b.bytesLen = 1), 2 * _ptr + 4, 'NvEventBatch.bytesLen');
  final viewSize = ffi.sizeOf<NvSceneView>();
  // 88 B of scalars + 19 pointers + 16 B (rounded to 8 B alignment: 256 on 64-bit, 184 on 32-bit).
  c.eq(viewSize, ((88 + 19 * _ptr + 16) + 7) & ~7, 'NvSceneView size (256 on 64-bit, 184 on 32-bit)');
  c.eq(ffi.sizeOf<NvOverlayItem>(), nvOverlayItemSize, 'NvOverlayItem size (32 B)');
  c.eq(ffi.sizeOf<NvParamOverride>(), nvParamOverrideSize, 'NvParamOverride size (32 B)');
  c.eq(ffi.sizeOf<NvAnimKeyframe>(), nvAnimKeyframeSize, 'NvAnimKeyframe size (32 B)');
  c.eq(ffi.sizeOf<NvCompositorAnimation>(), nvCompositorAnimationSize, 'NvCompositorAnimation size (96 B)');
  c.eq(ffi.sizeOf<NvTextRun>(), nvTextRunSize, 'NvTextRun size (56 B)');
  c.eq(ffi.sizeOf<NvParagraphSpan>(), nvParagraphSpanSize, 'NvParagraphSpan size (32 B)');
  c.eq(
    ffi.sizeOf<NvTextParagraphView>(),
    16 + 2 * ffi.sizeOf<NvStrSlice>() + 2 * _ptr + 8,
    'NvTextParagraphView size',
  );
  int viewOffset(void Function(NvSceneView v) write, [int width = 4]) =>
      _offsetOf<NvSceneView>(viewSize, (p) => write(p.ref), width);
  c.eq(viewOffset((v) => v.schemaHash = 1, 8), 0, 'schema_hash @0');
  c.eq(viewOffset((v) => v.frameId = 1, 8), 8, 'frame_id @8');
  c.eq(viewOffset((v) => v.nodeCapacity = 1), 16, 'node_capacity @16');
  c.eq(viewOffset((v) => v.tableCount = 1), 36, 'table_count @36');
  c.eq(viewOffset((v) => v.scrollCount = 1), 40, 'scroll_count @40');
  c.eq(viewOffset((v) => v.sceneEpoch = 1), 44, 'scene_epoch @44');
  c.eq(viewOffset((v) => v.dirtyResourceCount = 1), 48, 'dirty_resource_count @48');
  c.eq(viewOffset((v) => v.movedCount = 1), 52, 'moved_count @52');
  c.eq(viewOffset((v) => v.paragraphCount = 1), 56, 'paragraph_count @56');
  c.eq(viewOffset((v) => v.paragraphRunCount = 1), 60, 'paragraph_run_count @60');
  c.eq(viewOffset((v) => v.paragraphTextLen = 1), 64, 'paragraph_text_len @64');
  c.eq(viewOffset((v) => v.overlayCount = 1), 68, 'overlay_count @68');
  c.eq(viewOffset((v) => v.textSlabEpoch = 1, 8), 72, 'text_slab_epoch @72');
  c.eq(viewOffset((v) => v.paragraphEpoch = 1, 8), 80, 'paragraph_epoch @80');
  final p = ffi.Pointer<ffi.Uint32>.fromAddress(0x10);
  c.eq(viewOffset((v) => v.rows = p.cast(), _ptr), 88, 'rows @88');
  c.eq(viewOffset((v) => v.tables = p.cast(), _ptr), 88 + 6 * _ptr, 'tables');
  c.eq(viewOffset((v) => v.scrollOffsets = p.cast(), _ptr), 88 + 7 * _ptr, 'scroll_offsets');
  c.eq(viewOffset((v) => v.dirtyResources = p.cast(), _ptr), 88 + 8 * _ptr, 'dirty_resources');
  c.eq(viewOffset((v) => v.movedIndices = p.cast(), _ptr), 88 + 9 * _ptr, 'moved_indices');
  c.eq(viewOffset((v) => v.nodeToParagraph = p.cast(), _ptr), 88 + 10 * _ptr, 'node_to_paragraph');
  c.eq(viewOffset((v) => v.paragraphs = p.cast(), _ptr), 88 + 11 * _ptr, 'paragraphs');
  c.eq(viewOffset((v) => v.paragraphRuns = p.cast(), _ptr), 88 + 12 * _ptr, 'paragraph_runs');
  c.eq(viewOffset((v) => v.paragraphText = p.cast(), _ptr), 88 + 13 * _ptr, 'paragraph_text');
  c.eq(viewOffset((v) => v.overlays = p.cast(), _ptr), 88 + 14 * _ptr, 'overlays');
  c.eq(viewOffset((v) => v.facts = p.cast(), _ptr), 88 + 15 * _ptr, 'facts');
  c.eq(viewOffset((v) => v.factCount = 1, 4), 88 + 16 * _ptr, 'fact_count');
  c.eq(viewOffset((v) => v.compositorAnimationCount = 1, 4), 88 + 16 * _ptr + 4, 'compositor_animation_count');
  c.eq(viewOffset((v) => v.compositorAnimations = p.cast(), _ptr), 88 + 16 * _ptr + 8, 'compositor_animations');
  c.eq(viewOffset((v) => v.animKeyframes = p.cast(), _ptr), 88 + 17 * _ptr + 8, 'anim_keyframes');
  c.eq(viewOffset((v) => v.animKeyframeCount = 1, 4), 88 + 18 * _ptr + 8, 'anim_keyframe_count');
  c.eq(viewOffset((v) => v.paramOverrideCount = 1, 4), 88 + 18 * _ptr + 12, 'param_override_count');
  c.eq(viewOffset((v) => v.paramOverrides = p.cast(), _ptr), 88 + 18 * _ptr + 16, 'param_overrides is last');
  c.eq(_offsetOf<NvScrollOffset>(12, (s) => s.ref.y = 1, 4), 8, 'NvScrollOffset.y @8');
  int tableOffset(void Function(NvTableView t) write, [int width = 4]) =>
      _offsetOf<NvTableView>(ffi.sizeOf<NvTableView>(), (t) => write(t.ref), width);
  c.eq(tableOffset((t) => t.detachedCount = 1), 24, 'NvTableView.detached_count @24');
  c.eq(tableOffset((t) => t.rowIndexDirLen = 1), 28, 'NvTableView.row_index_dir_len @28');
  c.eq(tableOffset((t) => t.rowIndexPageCount = 1), 32, 'NvTableView.row_index_page_count @32');
  c.eq(tableOffset((t) => t.rows = p, _ptr), 40, 'NvTableView.rows @40');
  c.eq(tableOffset((t) => t.detachedOwners = p, _ptr), 40 + 3 * _ptr, 'NvTableView.detached_owners');
  c.eq(tableOffset((t) => t.rowIndexDir = p, _ptr), 40 + 4 * _ptr, 'NvTableView.row_index_dir');
  c.eq(tableOffset((t) => t.rowIndexPages = p, _ptr), 40 + 5 * _ptr, 'NvTableView.row_index_pages is last');

  // NvRuntimeConfig / NvRuntimeMetrics (Rust `layout_asserts.rs`) and the NvRuntimeApi vtable.
  c.eq(ffi.sizeOf<NvRuntimeConfig>(), 24, 'NvRuntimeConfig size');
  int configOffset(void Function(NvRuntimeConfig c) write) => _offsetOf<NvRuntimeConfig>(24, (p) => write(p.ref), 4);
  c.eq(configOffset((v) => v.surfaceId = 1), 0, 'config.surface_id @0');
  c.eq(configOffset((v) => v.width = 1), 4, 'config.width @4');
  c.eq(configOffset((v) => v.height = 1), 8, 'config.height @8');
  c.eq(configOffset((v) => v.scaleFactor = 1), 12, 'config.scale_factor @12');
  c.eq(configOffset((v) => v.flags = 1), 16, 'config.flags @16');
  c.eq(ffi.sizeOf<NvRuntimeMetrics>(), 64, 'NvRuntimeMetrics size');
  int metricsOffset(void Function(NvRuntimeMetrics m) write, [int width = 8]) =>
      _offsetOf<NvRuntimeMetrics>(64, (p) => write(p.ref), width);
  c.eq(metricsOffset((m) => m.frameId = 1), 0, 'metrics.frame_id @0');
  c.eq(metricsOffset((m) => m.reconcileUs = 1), 8, 'metrics.reconcile_us @8');
  c.eq(metricsOffset((m) => m.layoutUs = 1), 16, 'metrics.layout_us @16');
  c.eq(metricsOffset((m) => m.publishUs = 1), 24, 'metrics.publish_us @24');
  c.eq(metricsOffset((m) => m.wireBytesRx = 1), 32, 'metrics.wire_bytes_rx @32');
  c.eq(metricsOffset((m) => m.wireBytesTx = 1), 40, 'metrics.wire_bytes_tx @40');
  c.eq(metricsOffset((m) => m.liveNodes = 1, 4), 48, 'metrics.live_nodes @48');
  c.eq(metricsOffset((m) => m.dirtyNodes = 1, 4), 52, 'metrics.dirty_nodes @52');
  c.eq(metricsOffset((m) => m.pairConnected = 1, 4), 56, 'metrics.pair_connected @56');
  final apiSize = ffi.sizeOf<NvRuntimeApi>();
  final rawApiSize = 16 + nvRuntimeApiSlotCount * _ptr;
  final alignedApiSize = (rawApiSize + 7) & ~7;
  c.eq(
    apiSize == rawApiSize || (_ptr == 4 && apiSize == alignedApiSize),
    true,
    'NvRuntimeApi size ($apiSize): header + $nvRuntimeApiSlotCount slots (raw $rawApiSize, aligned $alignedApiSize)',
  );
  int apiOffset(void Function(NvRuntimeApi a) write, [int? width]) =>
      _offsetOf<NvRuntimeApi>(apiSize, (p) => write(p.ref), width ?? _ptr);
  c.eq(apiOffset((a) => a.abiVersion = 1, 4), 0, 'api.abi_version @0');
  c.eq(apiOffset((a) => a.structSize = 1, 4), 4, 'api.struct_size @4');
  c.eq(apiOffset((a) => a.schemaHash = 1, 8), 8, 'api.schema_hash @8');
  c.eq(ffi.sizeOf<NvSurfaceMeasure>(), 16, 'NvSurfaceMeasure size');
  int measureOffset(void Function(NvSurfaceMeasure m) write) => _offsetOf<NvSurfaceMeasure>(16, (p) => write(p.ref), 4);
  c.eq(measureOffset((m) => m.width = 1), 0, 'measure.width @0');
  c.eq(measureOffset((m) => m.height = 1), 4, 'measure.height @4');
  c.eq(measureOffset((m) => m.firstBaseline = 1), 8, 'measure.first_baseline @8');
  c.eq(measureOffset((m) => m.lastBaseline = 1), 12, 'measure.last_baseline @12');
  c.eq(apiOffset((a) => a.create = p.cast()), 16, 'api.create is slot 0');
  c.eq(apiOffset((a) => a.setParagraphMeasurer = p.cast()), 16 + 4 * _ptr, 'api.set_paragraph_measurer is slot 4');
  c.eq(apiOffset((a) => a.lastError = p.cast()), 16 + 27 * _ptr, 'api.last_error is slot 27');
  c.eq(apiOffset((a) => a.measureSurface = p.cast()), 16 + 28 * _ptr, 'api.measure_surface is slot 28');
  c.eq(apiOffset((a) => a.publishHostChannel = p.cast()), 16 + 36 * _ptr, 'api.publish_host_channel is slot 36');
  c.eq(apiOffset((a) => a.registerHostOps = p.cast()), 16 + 37 * _ptr, 'api.register_host_ops is slot 37');
  c.eq(ffi.sizeOf<NvTickOutcome>(), 16, 'sizeof(NvTickOutcome) == 16');
  c.eq(ffi.sizeOf<NvMemoryTrimReport>(), 24, 'sizeof(NvMemoryTrimReport) == 24');
  int reportOffset(void Function(NvMemoryTrimReport r) write, [int width = 8]) =>
      _offsetOf<NvMemoryTrimReport>(24, (p) => write(p.ref), width);
  c.eq(reportOffset((r) => r.participantsNotified = 1, 4), 0, 'report.participants_notified @0');
  c.eq(reportOffset((r) => r.bytesFreed = 1), 8, 'report.bytes_freed @8');
  c.eq(reportOffset((r) => r.entriesEvicted = 1), 16, 'report.entries_evicted @16');
  c.eq(apiOffset((a) => a.directSurfaceToken = p.cast()), 16 + (nvRuntimeApiSlotCount - 23) * _ptr, 'api.direct_surface_token');
  c.eq(apiOffset((a) => a.hitTestPainted = p.cast()), 16 + (nvRuntimeApiSlotCount - 22) * _ptr, 'api.hit_test_painted');
  c.eq(apiOffset((a) => a.moduleReload = p.cast()), 16 + (nvRuntimeApiSlotCount - 17) * _ptr, 'api.module_reload');
  c.eq(apiOffset((a) => a.loadAppModuleSymbol = p.cast()), 16 + (nvRuntimeApiSlotCount - 16) * _ptr, 'api.load_app_module_symbol');
  c.eq(apiOffset((a) => a.focusTraverse = p.cast()), 16 + (nvRuntimeApiSlotCount - 15) * _ptr, 'api.focus_traverse');
  c.eq(apiOffset((a) => a.dispatchEventsEx = p.cast()), 16 + (nvRuntimeApiSlotCount - 14) * _ptr, 'api.dispatch_events_ex');
  c.eq(apiOffset((a) => a.tickEx = p.cast()), 16 + (nvRuntimeApiSlotCount - 13) * _ptr, 'api.tick_ex');
  c.eq(apiOffset((a) => a.notifyMemoryPressure = p.cast()), 16 + (nvRuntimeApiSlotCount - 12) * _ptr, 'api.notify_memory_pressure');
  c.eq(apiOffset((a) => a.setGestureSettings = p.cast()), 16 + (nvRuntimeApiSlotCount - 11) * _ptr, 'api.set_gesture_settings');
  c.eq(apiOffset((a) => a.setReducedMotion = p.cast()), 16 + (nvRuntimeApiSlotCount - 10) * _ptr, 'api.set_reduced_motion');
  c.eq(apiOffset((a) => a.addTickHook = p.cast()), 16 + (nvRuntimeApiSlotCount - 9) * _ptr, 'api.add_tick_hook');
  c.eq(apiOffset((a) => a.removeTickHook = p.cast()), 16 + (nvRuntimeApiSlotCount - 8) * _ptr, 'api.remove_tick_hook');
  c.eq(apiOffset((a) => a.setLeafMeasurer = p.cast()), 16 + (nvRuntimeApiSlotCount - 7) * _ptr, 'api.set_leaf_measurer');
  c.eq(apiOffset((a) => a.setCompositorAnimCaps = p.cast()), 16 + (nvRuntimeApiSlotCount - 6) * _ptr, 'api.set_compositor_anim_caps');
  c.eq(apiOffset((a) => a.invokeHostService = p.cast()), 16 + (nvRuntimeApiSlotCount - 5) * _ptr, 'api.invoke_host_service');
  c.eq(apiOffset((a) => a.cancelHostRequest = p.cast()), 16 + (nvRuntimeApiSlotCount - 4) * _ptr, 'api.cancel_host_request');
  c.eq(apiOffset((a) => a.setHostEventCallback = p.cast()), 16 + (nvRuntimeApiSlotCount - 3) * _ptr, 'api.set_host_event_callback');
  c.eq(apiOffset((a) => a.frame0Key = p.cast()), 16 + (nvRuntimeApiSlotCount - 2) * _ptr, 'api.frame0_key');
  c.eq(apiOffset((a) => a.setParagraphPlaceholderMeasurer = p.cast()), 16 + (nvRuntimeApiSlotCount - 1) * _ptr, 'api.set_paragraph_placeholder_measurer is last');
  final api = NativeHeap.zeroed<NvRuntimeApi>(apiSize);
  try {
    c.eq(runtimeApiSlotsComplete(ffi.nullptr), false, 'NULL vtable is incomplete');
    c.eq(runtimeApiSlotsComplete(api), false, 'zeroed vtable is incomplete');
    api.cast<ffi.Uint8>().asTypedList(apiSize).fillRange(16, apiSize, 0x10);
    c.eq(runtimeApiSlotsComplete(api), true, 'every slot set');
    (api.cast<ffi.Uint8>() + 16 + 9 * _ptr).asTypedList(_ptr).fillRange(0, _ptr, 0);
    c.eq(runtimeApiSlotsComplete(api), false, 'one NULL slot is incomplete');
  } finally {
    NativeHeap.free(api);
  }

  // ---- untrusted ingress ----------------------------------------------------------------------
  final view = NativeHeap.zeroed<NvSceneView>(viewSize);
  final table = NativeHeap.zeroed<NvTableView>(ffi.sizeOf<NvTableView>());
  final words = NativeHeap.zeroed<ffi.Uint32>(64 * 4);
  // Native scene facts: every per-node fact reads `factStates` (all NONE), each scalar its own
  // zeroed `u32`.
  final factStates = NativeHeap.zeroed<ffi.Uint8>(64);
  final factScalars = NativeHeap.zeroed<ffi.Uint32>(nvSceneFactMax * 4);
  final factTable = NativeHeap.zeroed<NvSceneFact>(nvSceneFactMax * ffi.sizeOf<NvSceneFact>());
  try {
    void bindFacts(int cap) {
      final entries = sceneFactEntries(topLayerStates: Uint8List(cap), boxKinds: Uint8List(cap));
      for (var i = 0; i < entries.length; i++) {
        final e = entries[i];
        (factTable + i).ref
          ..factId = Key64(e.idLo, e.idHi).toBits()
          ..stride = e.stride
          ..count = e.count
          ..data = e.stride == 1 ? factStates : (factScalars + i).cast();
      }
      view.ref
        ..facts = factTable
        ..factCount = entries.length;
    }

    void reset() {
      view.cast<ffi.Uint8>().asTypedList(viewSize).fillRange(0, viewSize, 0);
      table.cast<ffi.Uint8>().asTypedList(ffi.sizeOf<NvTableView>()).fillRange(0, ffi.sizeOf<NvTableView>(), 0);
      view.ref.schemaHash = nvRuntimeSchemaHash.toBits();
      bindFacts(0);
    }

    void rejects(SceneErrorKind kind, String what, void Function(NvSceneView v) corrupt) {
      reset();
      corrupt(view.ref);
      final e = c.throwsA<SceneException>(() => readScene(view.ref), what);
      if (e != null) {
        c.eq(e.kind, kind, '$what kind');
      }
    }

    reset();
    c.eq(readScene(view.ref).nodeCapacity, 0, 'empty view (before the first frame) reads empty');
    c.eq(readScene(view.ref).facts.closeTarget, 0, 'empty view has no close target');
    rejects(SceneErrorKind.invalidSceneFact, 'view without facts', (v) => v.factCount = 0);
    rejects(SceneErrorKind.invalidSceneFact, 'fact table past NV_SCENE_FACT_MAX', (v) => v.factCount = nvSceneFactMax + 1);
    rejects(SceneErrorKind.missingSlab, 'NULL fact table with count', (v) => v.facts = ffi.nullptr);
    rejects(SceneErrorKind.invalidSceneFact, 'stale close target', (v) {
      factScalars[1] = 1 | (3 << 24);
    });
    factScalars[1] = 0;
    rejects(SceneErrorKind.schemaMismatch, 'foreign schema', (v) => v.schemaHash = 7);
    rejects(SceneErrorKind.missingSlab, 'NULL rows with capacity', (v) => v.nodeCapacity = 2);
    rejects(SceneErrorKind.missingSlab, 'NULL text slab with length', (v) => v.textSlabLen = 3);
    rejects(SceneErrorKind.missingSlab, 'NULL children with length', (v) => v.childrenSlabLen = 1);
    rejects(SceneErrorKind.missingSlab, 'NULL dirty indices with count', (v) => v.dirtyCount = 1);
    rejects(SceneErrorKind.missingSlab, 'NULL tables with count', (v) => v.tableCount = 1);
    rejects(SceneErrorKind.missingSlab, 'NULL scroll offsets with count', (v) => v.scrollCount = 1);
    rejects(SceneErrorKind.missingSlab, 'NULL dirty resources with count', (v) => v.dirtyResourceCount = 1);
    rejects(SceneErrorKind.missingSlab, 'NULL moved indices with count', (v) => v.movedCount = 1);
    rejects(SceneErrorKind.missingSlab, 'NULL overlays with count', (v) => v.overlayCount = 1);
    rejects(SceneErrorKind.missingSlab, 'misaligned overlays slab', (v) {
      v
        ..overlayCount = 1
        ..overlays = (words.cast<ffi.Uint8>() + 2).cast();
    });
    rejects(SceneErrorKind.missingSlab, 'misaligned children slab', (v) {
      v
        ..childrenSlabLen = 1
        ..childrenSlab = (words.cast<ffi.Uint8>() + 2).cast();
    });
    reset();
    view.ref
      ..tableCount = 1
      ..tables = (table.cast<ffi.Uint8>() + (_ptr ~/ 2)).cast();
    final alignErr = c.throwsA<SceneException>(() => readScene(view.ref), 'misaligned table views');
    if (alignErr != null) {
      c.eq(alignErr.kind, SceneErrorKind.missingSlab, 'misaligned table views kind');
      c.that(alignErr.message.contains('$_ptr-byte aligned'), 'tables alignment matches pointer size ($_ptr)');
    }
    rejects(SceneErrorKind.missingSlab, 'rows byte size past 32 bits', (v) {
      v
        ..nodeCapacity = 0xFFFFFFFF
        ..rows = words.cast()
        ..rects = words.cast();
    });
    reset();
    view.ref
      ..sceneEpoch = 9
      ..dirtyResourceCount = 2
      ..dirtyResources = words;
    words[0] = 3;
    words[1] = 7;
    final withResources = readScene(view.ref);
    c.eq(withResources.sceneEpoch, 9, 'scene epoch');
    c.eq(withResources.dirtyResources.toList().join(','), '3,7', 'dirty resources');
    words[0] = 0;
    words[1] = 0;
    rejects(SceneErrorKind.missingSlab, 'scroll slab with id 0', (v) {
      v
        ..scrollCount = 1
        ..scrollOffsets = words.cast();
    });
    void withTable(NvSceneView v, void Function(NvTableView t) set) {
      v
        ..tableCount = 1
        ..tables = table;
      table.ref
        ..keyLo = 1
        ..words = 1
        ..rows = words;
      set(table.ref);
    }

    rejects(SceneErrorKind.invalidTable, 'table words 0', (v) => withTable(v, (t) => t.words = 0));
    rejects(SceneErrorKind.invalidTable, 'table words > 32', (v) => withTable(v, (t) => t.words = maxTableWords + 1));
    rejects(SceneErrorKind.missingSlab, 'NULL table rows with rows', (v) => withTable(v, (t) {
          t
            ..rowCount = 2
            ..rows = ffi.nullptr;
        }));
    rejects(SceneErrorKind.missingSlab, 'NULL dirty owners with count', (v) => withTable(v, (t) => t.dirtyCount = 1));
    rejects(SceneErrorKind.missingSlab, 'NULL detached owners with count',
        (v) => withTable(v, (t) => t.detachedCount = 1));
    rejects(SceneErrorKind.invalidTable, 'table slot out of range', (v) => withTable(v, (t) => t.slot = 1000));
    rejects(SceneErrorKind.missingSlab, 'NULL row index dir with length', (v) => withTable(v, (t) => t.rowIndexDirLen = 1));
    rejects(SceneErrorKind.missingSlab, 'NULL row index pages with count', (v) => withTable(v, (t) => t.rowIndexPageCount = 1));
    rejects(SceneErrorKind.invalidTable, 'sparse rows without a row index', (v) => withTable(v, (t) {
          t
            ..rowCount = 1
            ..owners = words;
        }));
    words.asTypedList(4).setAll(0, [1, 0, 0, 0]);
    reset();
    withTable(view.ref, (t) => t.rowCount = 1);
    c.eq(readScene(view.ref).tables.length, 1, 'well-formed table view reads');

    // Moved indices are validated like dirty ones and read zero-copy.
    words.asTypedList(2).setAll(0, [1, 0]);
    reset();
    view.ref
      ..nodeCapacity = 2
      ..rows = NativeHeap.zeroed<NvNodeRow>(2 * ffi.sizeOf<NvNodeRow>())
      ..rects = NativeHeap.zeroed<NvLayoutRect>(2 * ffi.sizeOf<NvLayoutRect>())
      ..movedCount = 1
      ..movedIndices = words;
    bindFacts(2);
    try {
      c.eq(readScene(view.ref).movedIndices.join(','), '1', 'moved indices');
      words[0] = 2;
      final e = c.throwsA<SceneException>(() => readScene(view.ref), 'moved index >= capacity');
      c.eq(e?.kind, SceneErrorKind.missingSlab, 'moved index >= capacity kind');
    } finally {
      NativeHeap.free(view.ref.rows);
      NativeHeap.free(view.ref.rects);
    }

    // A sparse table resolves rows through the published row index in O(1): node index 300 lives
    // in directory slot 1 -> page 0, entry 300 & 255 = 44 holds `row + 1`.
    final index = NativeHeap.zeroed<ffi.Uint32>(4 * (2 + nvRowIndexPageLen));
    try {
      final ix = index.asTypedList(2 + nvRowIndexPageLen);
      ix[0] = nvRowIndexNoPage;
      ix[1] = 0;
      ix[2 + 44] = 2;
      words.asTypedList(4).setAll(0, [11, 22, 0xAB000005, 300 | (3 << 24)]);
      reset();
      withTable(view.ref, (t) {
        t
          ..rowCount = 2
          ..owners = words + 2
          ..rowIndexDirLen = 2
          ..rowIndexPageCount = 1
          ..rowIndexDir = index
          ..rowIndexPages = index + 2;
      });
      final sparse = readScene(view.ref).tables.single;
      c.eq(sparse.rowOfNode(300), 1, 'sparse row of node 300');
      c.eq(sparse.rowOf(300 | (3 << 24)), 1, 'sparse row of its live id');
      c.eq(sparse.rowOf(300 | (2 << 24)), null, 'stale generation misses');
      c.eq(sparse.rowOfNode(5), null, 'NO_PAGE directory slot misses');
      c.eq(sparse.rowOfNode(512), null, 'directory slot past the end misses');
      // 2^32 + 300 would wrap onto node 300 under dart2js's 32-bit shifts.
      c.eq(sparse.rowOfNode(0x100000000 + 300), null, 'index past 24 bits misses');
    } finally {
      NativeHeap.free(index);
    }
  } finally {
    NativeHeap.free(view);
    NativeHeap.free(table);
    NativeHeap.free(words);
    NativeHeap.free(factStates);
    NativeHeap.free(factScalars);
    NativeHeap.free(factTable);
  }
}

extension on Key64 {
  int toBits() => (hi << 32) | lo;
}
