/// Generic 128-slot dense dispatch table + 4×32-bit web-safe bitmask for module table painters
/// (`NvTablePainter` / `NvTableLayerPainter`), resolved once per `(sceneEpoch, tableLayoutHash)`.
///
/// Hot-path guarantees per node (zero per-node closures or allocations):
/// - Plain node (no matching plugin table): 4 bitwise ANDs + 1 branch, zero loops, zero `rowOf`.
/// - Single-plugin node matching `primary_slot`: direct O(1) slot lookup, zero loops.
/// - Single-plugin modifier node (`primary_slot` is another table or `0xFF`): O(1) single-bit slot
///   extraction, zero loops.
/// - Multi-plugin node: bounded walk over compact `_activeSlots` preserving registration order.
library;

import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ChangeNotifier;
import 'package:nativeview_host/nativeview_host.dart';

/// Public repaint trigger for [NvTablePainter] and [NvTableLayerPainter] leaves that schedule
/// asynchronous canvas repaints (decoded images, shader frames, external textures) without
/// reaching into `ChangeNotifier`'s `@protected` `notifyListeners` member.
final class NvRepaintNotifier extends ChangeNotifier {
  bool _disposed = false;

  /// Whether [dispose] has been called on this notifier.
  bool get isDisposed => _disposed;

  /// Schedules a repaint for attached listeners when not yet disposed.
  void notifyRepaint() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    super.dispose();
  }
}

/// A module leaf the Flutter host registers for one node table: an `NvTablePainter`,
/// `NvTableLayerPainter` or `NvTableOverlay`. The host reports the [tableKey] of every registered
/// leaf to the runtime (`nvHostToolkitFlutter`), so controls choose the leaves it realizes.
abstract interface class NvTableLeaf {
  /// Published word-table key this leaf realizes.
  Key64 get tableKey;
}

final class NvSlotDispatch<P extends NvTableLeaf> {
  NvSlotDispatch(this._items) {
    if (_items.length > 1) {
      final seen = <Key64>{};
      for (final item in _items) {
        final key = item.tableKey;
        if (!seen.add(key)) {
          throw ArgumentError.value(key, 'tableKey', 'Duplicate table painter registration for $key');
        }
      }
    }
  }

  /// Returned by [matchSlot] when no registered plugin is attached to the node.
  static const int matchNone = -1;

  /// Returned by [matchSlot] when two or more registered plugins are attached to the node.
  static const int matchMultiple = -2;

  final List<P> _items;

  final List<P?> _bySlot = List<P?>.filled(maxTableSlots, null);
  final List<TableReader?> _tables = List<TableReader?>.filled(maxTableSlots, null);
  final Uint8List _activeSlots = Uint8List(maxTableSlots);
  int _activeCount = 0;
  int _mask0 = 0, _mask1 = 0, _mask2 = 0, _mask3 = 0;

  bool get isActive => _activeCount > 0;
  int get activeSlotCount => _activeCount;
  int activeSlotAt(int i) => _activeSlots[i];
  P itemAt(int slot) => _bySlot[slot]!;
  TableReader? tableAt(int slot) => _tables[slot];

  /// Row index of live node [index] in bound table [slot], or `-1` when absent or empty.
  int rowAtSlot(SceneReader s, int index, int slot) {
    final table = _tables[slot];
    return table == null || table.rowCount == 0 ? -1 : s.rowOf(table, index);
  }

  /// Rebinds plugin keys to their published slots for a new `(sceneEpoch, tableLayoutHash)`.
  void resolve(SceneReader s) {
    for (var i = 0; i < _activeCount; i++) {
      final slot = _activeSlots[i];
      _bySlot[slot] = null;
      _tables[slot] = null;
    }
    _activeCount = 0;
    _mask0 = _mask1 = _mask2 = _mask3 = 0;
    for (final item in _items) {
      final t = s.findTable(item.tableKey);
      if (t == null) {
        continue;
      }
      final slot = t.slot;
      _activeSlots[_activeCount++] = slot;
      _bySlot[slot] = item;
      final bit = 1 << (slot & 31);
      switch (slot >>> 5) {
        case 0:
          _mask0 |= bit;
        case 1:
          _mask1 |= bit;
        case 2:
          _mask2 |= bit;
        case 3:
          _mask3 |= bit;
      }
    }
  }

  /// Binds this frame's borrowed [TableReader]s in O(active slots).
  void bindFrame(SceneReader s) {
    for (var i = 0; i < _activeCount; i++) {
      final slot = _activeSlots[i];
      _tables[slot] = s.tableAtSlot(slot);
    }
  }

  /// Releases borrowed [TableReader] references at the end of a paint pass.
  void clearFrame() {
    for (var i = 0; i < _activeCount; i++) {
      _tables[_activeSlots[i]] = null;
    }
  }

  /// `true` when at least one resolved table carries live rows in [s].
  bool hasAnyLiveRows(SceneReader s) {
    for (var i = 0; i < _activeCount; i++) {
      final t = s.tableAtSlot(_activeSlots[i]);
      if (t != null && t.rowCount > 0) {
        return true;
      }
    }
    return false;
  }

  /// Classifies which registered plugin slot(s) are attached to node [index]:
  /// [matchNone] (`-1`), a single matching slot (`0..127`), or [matchMultiple] (`-2`).
  int matchSlot(SceneReader s, int index) {
    if (_activeCount == 0) {
      return matchNone;
    }
    final m0 = s.tableSetWord(index, 0) & _mask0;
    final m1 = s.tableSetWord(index, 1) & _mask1;
    final m2 = s.tableSetWord(index, 2) & _mask2;
    final m3 = s.tableSetWord(index, 3) & _mask3;
    if ((m0 | m1 | m2 | m3) == 0) {
      return matchNone;
    }
    final primary = s.primarySlot(index);
    if (primary < maxTableSlots && _isSoleSlot(primary, m0, m1, m2, m3)) {
      return primary;
    }
    final sole = _singleBitSlot(m0, m1, m2, m3);
    return sole >= 0 ? sole : matchMultiple;
  }

  static bool _isSoleSlot(int slot, int m0, int m1, int m2, int m3) {
    final w = slot >>> 5;
    final bit = 1 << (slot & 31);
    return m0 == (w == 0 ? bit : 0) &&
        m1 == (w == 1 ? bit : 0) &&
        m2 == (w == 2 ? bit : 0) &&
        m3 == (w == 3 ? bit : 0);
  }

  static int _singleBitSlot(int m0, int m1, int m2, int m3) {
    final nonZero = (m0 != 0 ? 1 : 0) + (m1 != 0 ? 1 : 0) + (m2 != 0 ? 1 : 0) + (m3 != 0 ? 1 : 0);
    if (nonZero != 1) {
      return -1;
    }
    final int word;
    final int base;
    if (m0 != 0) {
      word = m0;
      base = 0;
    } else if (m1 != 0) {
      word = m1;
      base = 32;
    } else if (m2 != 0) {
      word = m2;
      base = 64;
    } else {
      word = m3;
      base = 96;
    }
    return (word & (word - 1)) == 0 ? base + (word.bitLength - 1) : -1;
  }
}
