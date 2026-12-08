part of 'canvas_controller.dart';

/// [NvSceneResources] over the session's `resource_payload`: valid inside [NvCanvasController.withTree].
final class _SessionResources implements NvSceneResources {
  _SessionResources(this.session);
  final RuntimeSession session;
  @override
  final ResourceVersions versions = ResourceVersions();
  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = session.resourcePayload(resourceId);
    return entry != null && entry.$1 == expectedKind ? entry.$2 : null;
  }
}

final Expando<Map<Key64, NvTableOverlay<NvOverlayNodeSnapshot>>> _leafMeasurerState =
    Expando<Map<Key64, NvTableOverlay<NvOverlayNodeSnapshot>>>('nvLeafMeasurers');

/// Intrinsic leaf-measurer registration helpers for [NvCanvasController] (ABI v19).
extension NvCanvasControllerLeafMeasurer on NvCanvasController {
  /// Registers a host intrinsic leaf measurer for [tableKey] and schedules a relayout tick.
  void setLeafMeasurer(Key64 tableKey, NvLeafMeasurer measurer) {
    final map = _leafMeasurerState[this];
    if (isDisposed || map == null) return;
    session.setLeafMeasurer(tableKey, measurer);
    map.remove(tableKey);
    scheduleTick();
  }

  /// Clears any registered leaf measurer for [tableKey] and schedules a relayout tick.
  void clearLeafMeasurer(Key64 tableKey) {
    final map = _leafMeasurerState[this];
    if (isDisposed || map == null) return;
    session.clearLeafMeasurer(tableKey);
    map.remove(tableKey);
    scheduleTick();
  }

  /// Synchronizes `hasLeafMeasurer == true` entries from [overlays] onto [session], replacing
  /// changed instances and clearing removed ones. Returns `true` if any registration changed.
  bool syncOverlayLeafMeasurers(Iterable<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays) {
    final map = _leafMeasurerState[this];
    if (isDisposed || map == null) return false;
    final desired = <Key64, NvTableOverlay<NvOverlayNodeSnapshot>>{};
    if (overlays != null) {
      for (final ov in overlays) {
        if (ov.hasLeafMeasurer) desired[ov.tableKey] = ov;
      }
    }
    var changed = false;
    for (final key in map.keys.toList()) {
      if (!desired.containsKey(key)) {
        try {
          session.clearLeafMeasurer(key);
          map.remove(key);
          changed = true;
        } on RuntimeException catch (e, st) {
          _report(e, st);
        }
      }
    }
    for (final MapEntry(:key, :value) in desired.entries) {
      if (identical(map[key], value)) continue;
      try {
        session.setLeafMeasurer(key, (input, textMeasurer) {
          final sz = value.measureLeaf(input, textMeasurer);
          return sz == null ? null : NvLeafMeasureSize(sz.width, sz.height);
        });
        map[key] = value;
        changed = true;
      } on RuntimeException catch (e, st) {
        _report(e, st);
      }
    }
    if (changed) scheduleTick();
    return changed;
  }

  /// Returns `true` when [hit] is [overlayNodeId] or a descendant of it in the published scene.
  bool isHitWithinOverlay(int hit, int overlayNodeId) {
    if (hit == 0 || overlayNodeId == 0) return false;
    if (hit == overlayNodeId) return true;
    if (isDisposed) return false;
    return withTree((t) {
      var cur = t.s.indexOf(hit);
      for (var depth = 0; cur > 0 && depth < 64; depth++) {
        if (t.s.nodeId(cur) == overlayNodeId) return true;
        final pid = t.s.parentId(cur);
        if (pid == 0) return false;
        cur = t.s.indexOf(pid);
      }
      return false;
    });
  }

  /// Light-dismisses any open non-modal popover outside [point] when a mounted overlay widget
  /// absorbs a primary press before [RenderNvCanvas] sees it.
  void lightDismissOnOverlayPress(Offset point, {int timestampUs = 0, int? knownHit}) {
    if (isDisposed) return;
    final hit = knownHit ?? pressHit(point) ?? 0;
    final closes = <int>[];
    final shouldDismiss = withTree((t) {
      final ov = t.s.overlays;
      if (ov.count == 0) return false;
      final res = ov.pressOutcome(point.dx, point.dy, hit, dismiss: closes.add);
      return res.kind == OverlayPressKind.lightDismiss && !res.modalBarrier && closes.isNotEmpty;
    });
    if (shouldDismiss) {
      final ts = timestampUs != 0 ? timestampUs : NvCanvasController._nowUs();
      dispatch(<RuntimeEvent>[
        for (final id in closes) RuntimeEvent.custom(id, 'close', flags: nvEventFlagNoBubble, timestampUs: ts),
      ]);
    }
  }

  /// Synchronizes press focus when a non-focus-owning mounted overlay widget absorbs a primary
  /// press before [RenderNvCanvas] receives it (no-op on test fakes and modal backdrops).
  bool focusOverlayOnPress(Offset point, {int? knownHit}) {
    if (isDisposed || _leafMeasurerState[this] == null) return false;
    if (isBlockedByModalBackdrop(point)) return false;
    final hit = knownHit ?? pressHit(point);
    if (hit != null && hit != 0) {
      focusOnPress(hit);
      return true;
    }
    return false;
  }
}
