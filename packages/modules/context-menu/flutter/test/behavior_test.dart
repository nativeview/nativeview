import 'dart:typed_data';
import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_context_menu_flutter/nativeview_context_menu_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final _contextMenuShape = TableShape(
  ContextMenuTable.key,
  ContextMenuTable.words,
  !ContextMenuTable.dense,
  ContextMenuTable.defaults,
);

final class _MapResources implements NvSceneResources {
  _MapResources(this._entries);

  final Map<int, ({Key64 kind, Uint8List bytes})> _entries;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = _entries[resourceId];
    if (entry == null || entry.kind != expectedKind) return null;
    return entry.bytes;
  }
}

Uint8List _encodeDeferredEmptyEntry(int revision, int deferredId) {
  final words = Uint32List.fromList(<int>[nvContextMenuWireVersion, revision, 1, deferredId, 0]);
  return words.buffer.asUint8List();
}

void main() {
  test('NvContextMenuFlutterOverlay advertises ContextMenuTable.key and preserves table painting', () {
    const overlay = NvContextMenuFlutterOverlay();
    expect(overlay.tableKey, ContextMenuTable.key);
    expect(overlay.suppressesTablePainter, isFalse);
  });

  test('NvContextMenuFlutterOverlay captures label, spec, and deferred payloads from scene resources', () {
    const spec = NvContextMenuSpec(
      title: 'Card actions',
      items: <NvContextMenuItem>[
        NvContextMenuItem.action(id: 1, title: 'Copy'),
        NvContextMenuItem.deferred(deferredId: 7),
      ],
    );
    final specBytes = NvContextMenuCodec.encodeSpec(spec)!;
    final deferredBytes = _encodeDeferredEmptyEntry(3, 7);

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 120));
    final target = b.node(const Rect.fromLTWH(10, 10, 100, 40), parent: root);
    b
      ..pinSlot(_contextMenuShape, 25)
      ..str(_contextMenuShape, target, ContextMenuTable.label, 'Card menu')
      ..bits(_contextMenuShape, target, ContextMenuTable.spec, 11)
      ..bits(_contextMenuShape, target, ContextMenuTable.deferredResolution, 12);

    final resources = _MapResources(<int, ({Key64 kind, Uint8List bytes})>{
      11: (kind: ContextMenuTable.specResourceKind, bytes: specBytes),
      12: (kind: ContextMenuTable.deferredResolutionResourceKind, bytes: deferredBytes),
    });

    const overlay = NvContextMenuFlutterOverlay();
    final captured = captureTableOverlays(
      b.tree(),
      const <NvTableOverlay<NvOverlayNodeSnapshot>>[overlay],
      resources: resources,
    );
    expect(captured.entries, hasLength(1));
    final snap = captured.entries.single.snapshot as NvContextMenuOverlaySnapshot;
    expect(snap.label, 'Card menu');
    expect(snap.spec, spec);
    expect(snap.deferred.revision, 3);
    expect(snap.deferred.entries[7], isEmpty);
    expect(snap.disabled, isFalse);
  });
}
