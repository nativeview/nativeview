import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:test/test.dart';

void main() {
  test('ContextMenuSpec roundtrip, submenus, preview, and validation', () {
    const spec = NvContextMenuSpec(
      title: 'Card',
      preview: NvContextMenuPreviewConfig(
        customNodeId: 12,
        width: 240,
        height: 160,
        borderRadius: 12,
        commitStyle: NvPreviewCommitStyle.pop,
      ),
      accessories: <NvContextMenuAccessory>[
        NvContextMenuAccessory(
          nodeId: 13,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.top,
          alignment: NvAccessoryAlignment.center,
          offsetX: 0,
          offsetY: -12,
          interactive: true,
        ),
        NvContextMenuAccessory(
          nodeId: 14,
          location: NvAccessoryLocation.menu,
          edge: NvAccessoryEdge.bottom,
          alignment: NvAccessoryAlignment.end,
          offsetX: -4,
          offsetY: 8,
          interactive: false,
        ),
      ],
      items: <NvContextMenuItem>[
        NvContextMenuItem.action(
          id: 1,
          title: 'Pin',
          subtitle: 'Keep at top',
          icon: 'pin',
          attributes: nvActionAttrKeepsPresented,
          state: NvMenuItemState.on,
        ),
        NvContextMenuItem.submenu(
          id: 10,
          title: 'Sort',
          options: nvSubmenuOptDisplayInline | nvSubmenuOptSingleSelection,
          children: <NvContextMenuItem>[
            NvContextMenuItem.action(id: 11, title: 'Name', state: NvMenuItemState.mixed),
          ],
        ),
        NvContextMenuItem.separator(),
        NvContextMenuItem.deferred(deferredId: 42),
        NvContextMenuItem.action(
          id: 99,
          title: 'Delete',
          attributes: nvActionAttrDestructive,
        ),
      ],
    );

    final bytes = NvContextMenuCodec.encodeSpec(spec);
    expect(bytes, isNotNull);
    final decoded = NvContextMenuCodec.decodeSpec(bytes!);
    expect(decoded, isNotNull);
    expect(decoded, spec);
    expect(decoded!.title, 'Card');
    expect(decoded.accessories.length, 2);
    expect(decoded.accessories[0].nodeId, 13);
    expect(decoded.accessories[0].offsetY, -12.0);
    expect(decoded.accessories[1].nodeId, 14);
    expect(decoded.accessories[1].interactive, isFalse);
    expect(decoded.preview?.commitStyle, NvPreviewCommitStyle.pop);
    expect(decoded.items.length, 5);
    expect(decoded.items[0].keepsMenuPresented, isTrue);
    expect(decoded.items[4].isDestructive, isTrue);

    final badVer = bytes.sublist(0);
    badVer[0] = 1;
    expect(NvContextMenuCodec.decodeSpec(badVer), isNull);

    final badCount = bytes.sublist(0);
    badCount[8] = 0;
    expect(NvContextMenuCodec.decodeSpec(badCount), isNull);

    final badBits = bytes.sublist(0);
    badBits[(nvContextMenuSpecHeaderWords + 1) * 4 + 3] |= 0x02;
    expect(NvContextMenuCodec.decodeSpec(badBits), isNull);
  });
}
