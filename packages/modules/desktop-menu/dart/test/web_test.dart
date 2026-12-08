import 'dart:typed_data';

import 'package:nativeview_desktop_menu_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe desktop menu types round-trip wire and binary codecs', () {
    const item = MenuItemSpec(
      id: 101,
      parentId: 0,
      kind: MenuItemKind.action,
      role: PredefinedMenuRole.none,
      label: 'New Window',
      accelerator: 'CmdOrCtrl+N',
      enabled: true,
      checked: false,
      radioGroup: 0,
    );
    final w = WireWriter();
    item.encodeWire(w);
    final decoded = MenuItemSpec.decodeWire(WireReader(w.toBytes()));
    expect(decoded.id, 101);
    expect(decoded.kind, MenuItemKind.action);
    expect(decoded.label, 'New Window');
    expect(decoded.accelerator, 'CmdOrCtrl+N');
    expect(decoded.enabled, isTrue);

    final tray = TrayIconSpec(
      trayId: 7,
      title: 'NV',
      tooltip: 'NativeView Status',
      accessibleLabel: 'NativeView Tray',
      iconFrames: <TrayIconFrame>[
        TrayIconFrame(
          width: 1,
          height: 1,
          scaleX100: 200,
          rgba: Uint8List.fromList(<int>[0x10, 0x20, 0x30, 0xFF]),
        ),
      ],
      isTemplate: true,
      visible: true,
      menuOnLeftClick: false,
      menuItems: const <MenuItemSpec>[item],
    );
    final tw = WireWriter();
    tray.encodeWire(tw);
    final decodedTray = TrayIconSpec.decodeWire(WireReader(tw.toBytes()));
    expect(decodedTray.trayId, 7);
    expect(decodedTray.iconFrames.length, 1);
    expect(decodedTray.iconFrames.single.scaleX100, 200);
    expect(decodedTray.menuItems.single.id, 101);

    const anchor = TrayAnchorRect(
      x: 1200.0,
      y: 0.0,
      width: 24.0,
      height: 22.0,
      scaleFactor: 2.0,
      displayId: 1,
      barEdge: BarEdge.top,
      isExact: true,
      reserved0: 0,
      reserved1: 0,
    );
    final bin = BinWriter();
    anchor.encodeBin(bin);
    final decodedAnchor = TrayAnchorRect.decodeBin(BinReader(bin.toBytes()));
    expect(decodedAnchor.barEdge, BarEdge.top);
    expect(decodedAnchor.scaleFactor, closeTo(2.0, 1e-6));
    expect(decodedAnchor.isExact, isTrue);
  });
}
