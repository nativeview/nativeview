import 'dart:typed_data';

import 'package:nativeview_app_scene_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe app-scene types round-trip wire and binary codecs', () {
    final openSpec = SurfaceOpenSpec(
      surfaceKey: 'tray-popover',
      singleton: true,
      role: SurfaceRole.anchoredFlyout,
      title: 'Quick Panel',
      initialProps: Uint8List.fromList(<int>[0xA1, 0xB2]),
      initialBounds: const ScreenRect(x: 100.0, y: 40.0, width: 320.0, height: 420.0),
      minSize: const Size2f(width: 240.0, height: 200.0),
      maxSize: const Size2f(width: 600.0, height: 800.0),
      flags: 0x05,
      parentSurfaceId: 1,
      anchorKind: FlyoutAnchorKind.statusItem,
      anchorId: 7,
      anchorRect: const ScreenRect(x: 900.0, y: 0.0, width: 24.0, height: 22.0),
      preferredEdge: FlyoutEdge.bottom,
      chrome: FlyoutChrome.attachedPopover,
      sizing: FlyoutSizing.intrinsic,
      dismiss: DismissPolicy.transient,
      material: SurfaceMaterial.popoverVibrancy,
      hibernateOnDismiss: true,
      followActiveSpace: true,
    );
    final w = WireWriter();
    openSpec.encodeWire(w);
    final decoded = SurfaceOpenSpec.decodeWire(WireReader(w.toBytes()));
    expect(decoded.surfaceKey, 'tray-popover');
    expect(decoded.singleton, isTrue);
    expect(decoded.role, SurfaceRole.anchoredFlyout);
    expect(decoded.anchorKind, FlyoutAnchorKind.statusItem);
    expect(decoded.preferredEdge, FlyoutEdge.bottom);
    expect(decoded.initialProps, <int>[0xA1, 0xB2]);

    const display = DisplayInfo(
      displayId: 1,
      boundsX: 0.0,
      boundsY: 0.0,
      boundsWidth: 1512.0,
      boundsHeight: 982.0,
      workX: 0.0,
      workY: 32.0,
      workWidth: 1512.0,
      workHeight: 950.0,
      scaleFactor: 2.0,
      isPrimary: true,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
    );
    final bin = BinWriter();
    display.encodeBin(bin);
    final decodedDisplay = DisplayInfo.decodeBin(BinReader(bin.toBytes()));
    expect(decodedDisplay.displayId, 1);
    expect(decodedDisplay.boundsWidth, closeTo(1512.0, 1e-6));
    expect(decodedDisplay.isPrimary, isTrue);
  });
}
