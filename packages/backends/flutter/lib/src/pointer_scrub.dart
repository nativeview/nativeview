/// Feeds the pointer that opened a menu, and still holds it, to the core scrub state machine
/// (`SCRUB` samples) and applies what core decides.
library;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'canvas_controller.dart';

/// The `nvPointerType*` code of a Flutter pointer device.
int nvPointerTypeOf(PointerDeviceKind kind) => switch (kind) {
      PointerDeviceKind.touch => nvPointerTypeTouch,
      PointerDeviceKind.stylus || PointerDeviceKind.invertedStylus => nvPointerTypePen,
      _ => nvPointerTypeMouse,
    };

/// What releasing a held pointer somewhere would activate.
sealed class NvScrubHit {
  const NvScrubHit();
}

/// An NV node: core drives its `:active` / `:hover` state and its `Press`.
final class NvScrubNode extends NvScrubHit {
  const NvScrubNode(this.nodeId);

  final int nodeId;
}

/// A row of the host's own menu: highlighted and activated here once core says so.
abstract interface class NvScrubRow implements NvScrubHit {
  set scrubbed(bool value);
  void commit();
}

/// Press-drag-release over an open menu. Reused between menus.
final class NvPointerScrub {
  NvPointerScrub({required this.controller, required this.hitTest});

  final NvCanvasController Function() controller;

  /// The target under a global position right now, or `null`.
  final NvScrubHit? Function(Offset global) hitTest;

  PointerEvent? _contact;
  NvScrubRow? _row;

  bool get isActive => _contact != null;

  static int pointerIdOf(PointerEvent e) => e.kind == PointerDeviceKind.mouse ? 1 : e.pointer;

  /// The menu opened while the pointer of [contact] rests where [contact] says.
  void begin(PointerEvent contact) {
    cancel();
    _contact = contact;
    _send(NvInteractionEvent.pointerDown, contact, null);
  }

  /// Another pointer went down: core ends the scrub without activation.
  void secondPointer(PointerEvent e) {
    if (_contact == null) return;
    _send(NvInteractionEvent.pointerDown, e, null);
    _finish();
  }

  void move(PointerEvent e) {
    if (e.pointer != _contact?.pointer) return;
    _contact = e;
    final hit = hitTest(e.position);
    final outcome = _send(NvInteractionEvent.pointerMove, e, hit);
    _highlight(outcome & nvPointerOutcomeTargeted != 0 && hit is NvScrubRow ? hit : null);
  }

  /// The pointer was released: activates what lies under it, if core says so.
  void up(PointerEvent e) {
    if (e.pointer != _contact?.pointer) return;
    final hit = hitTest(e.position);
    // Ended first: an activated node may close the menu, which cancels.
    _finish();
    final outcome = _send(NvInteractionEvent.pointerUp, e, hit);
    if (outcome & nvPointerOutcomeTargeted != 0 && hit is NvScrubRow) hit.commit();
  }

  /// The gesture was cancelled or the menu closed: ends without activation.
  void cancel() {
    final contact = _contact;
    if (contact == null) return;
    _finish();
    _send(NvInteractionEvent.pointerCancel, contact, null);
  }

  void _finish() {
    _contact = null;
    _highlight(null);
  }

  void _highlight(NvScrubRow? row) {
    if (identical(row, _row)) return;
    _row?.scrubbed = false;
    row?.scrubbed = true;
    _row = row;
  }

  int _send(NvInteractionEvent kind, PointerEvent e, NvScrubHit? hit) {
    final c = controller();
    if (c.isDisposed) return 0;
    return c.dispatchPointer(RuntimeEvent.pointerScrub(
      kind,
      e.position.dx,
      e.position.dy,
      pointerId: pointerIdOf(e),
      pointerType: nvPointerTypeOf(e.kind),
      nodeId: hit is NvScrubNode ? hit.nodeId : 0,
      // Core only compares tokens; 31 bits keep an identity hash a valid nonzero `u32`.
      hostRow: hit is NvScrubRow ? (identityHashCode(hit) & 0x7FFFFFFF) | 1 : 0,
      timestampUs: e.timeStamp.inMicroseconds,
    ));
  }
}
