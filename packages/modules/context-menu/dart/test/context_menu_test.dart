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
      auxiliaryPreviewNodeId: 13,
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
    expect(decoded!.title, 'Card');
    expect(decoded.auxiliaryPreviewNodeId, 13);
    expect(decoded.preview?.commitStyle, NvPreviewCommitStyle.pop);
    expect(decoded.items.length, 5);
    expect(decoded.items[0].keepsMenuPresented, isTrue);
    expect(decoded.items[4].isDestructive, isTrue);

    final bad = bytes.sublist(0);
    bad[0] = 99;
    expect(NvContextMenuCodec.decodeSpec(bad), isNull);
  });
}
