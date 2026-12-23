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

    // Finite f64 values that overflow IEEE-754 f32 must be rejected on encode.
    expect(
      NvContextMenuCodec.encodeSpec(const NvContextMenuSpec(
        accessories: <NvContextMenuAccessory>[
          NvContextMenuAccessory(nodeId: 13, offsetX: 1e40),
        ],
      )),
      isNull,
    );
    expect(
      NvContextMenuCodec.encodeSpec(const NvContextMenuSpec(
        accessories: <NvContextMenuAccessory>[
          NvContextMenuAccessory(nodeId: 13, offsetY: -1e40),
        ],
      )),
      isNull,
    );
    expect(
      NvContextMenuCodec.encodeSpec(const NvContextMenuSpec(
        preview: NvContextMenuPreviewConfig(width: 1e40, height: 100),
      )),
      isNull,
    );
    expect(
      NvContextMenuCodec.encodeSpec(const NvContextMenuSpec(
        preview: NvContextMenuPreviewConfig(width: 100, height: 1e40),
      )),
      isNull,
    );
    expect(
      NvContextMenuCodec.encodeSpec(const NvContextMenuSpec(
        preview: NvContextMenuPreviewConfig(borderRadius: 1e40),
      )),
      isNull,
    );
  });

  test('nvComputeAccessoryRects anchors, aligns, mirrors RTL, stacks siblings, and clamps to viewport', () {
    const preview = NvAccessoryRect(100, 120, 200, 100);
    const menu = NvAccessoryRect(100, 240, 220, 180);
    const viewport = NvAccessoryRect(0, 0, 400, 500);

    // Preview top-center + stacked sibling on same edge + menu bottom-end + leading/trailing.
    const accessories = <NvContextMenuAccessory>[
      NvContextMenuAccessory(
        nodeId: 1,
        location: NvAccessoryLocation.preview,
        edge: NvAccessoryEdge.top,
        alignment: NvAccessoryAlignment.center,
        offsetX: 0,
        offsetY: -12,
      ),
      NvContextMenuAccessory(
        nodeId: 2,
        location: NvAccessoryLocation.preview,
        edge: NvAccessoryEdge.top,
        alignment: NvAccessoryAlignment.start,
        offsetX: 0,
        offsetY: -12,
      ),
      NvContextMenuAccessory(
        nodeId: 3,
        location: NvAccessoryLocation.menu,
        edge: NvAccessoryEdge.bottom,
        alignment: NvAccessoryAlignment.end,
        offsetX: -4,
        offsetY: 8,
      ),
      NvContextMenuAccessory(
        nodeId: 4,
        location: NvAccessoryLocation.preview,
        edge: NvAccessoryEdge.trailing,
        alignment: NvAccessoryAlignment.center,
        offsetX: 10,
        offsetY: 0,
      ),
    ];
    final sizes = <({double width, double height})>[
      (width: 120, height: 36),
      (width: 80, height: 30),
      (width: 100, height: 32),
      (width: 90, height: 40),
    ];

    final ltr = nvComputeAccessoryRects(
      accessories,
      sizes,
      previewRect: preview,
      menuRect: menu,
      viewport: viewport,
      viewportMargin: 8,
    );
    expect(ltr, hasLength(4));
    // 0: centered on preview x=100+(200-120)/2=140, y=120-36-12=72
    expect(ltr[0], const NvAccessoryRect(140, 72, 120, 36));
    // 1: start-aligned on preview x=100, stacked above 0: y=120-30-12-(36+8)=34
    expect(ltr[1], const NvAccessoryRect(100, 34, 80, 30));
    // 2: end-aligned on menu x=100+220-100-4=216, y=420+8=428
    expect(ltr[2], const NvAccessoryRect(216, 428, 100, 32));
    // 3: trailing preview x=300+10=310 -> clamped to 400-8-90=302, y=120+(100-40)/2=150
    expect(ltr[3], const NvAccessoryRect(302, 150, 90, 40));

    // RTL flips leading/trailing, start/end on horizontal edges, and leading/trailing offsetX.
    final rtl = nvComputeAccessoryRects(
      <NvContextMenuAccessory>[
        const NvContextMenuAccessory(
          nodeId: 10,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.top,
          alignment: NvAccessoryAlignment.start,
        ),
        const NvContextMenuAccessory(
          nodeId: 11,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.leading,
          alignment: NvAccessoryAlignment.end,
          offsetX: -8,
        ),
        const NvContextMenuAccessory(
          nodeId: 13,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.trailing,
          alignment: NvAccessoryAlignment.center,
          offsetX: 10,
        ),
      ],
      <({double width, double height})>[
        (width: 60, height: 24),
        (width: 50, height: 30),
        (width: 40, height: 20),
      ],
      previewRect: preview,
      menuRect: menu,
      viewport: viewport,
      viewportMargin: 8,
      isRtl: true,
    );
    // Start in RTL aligns to right edge of preview: 100 + 200 - 60 = 240.
    expect(rtl[0], const NvAccessoryRect(240, 96, 60, 24));
    // Leading (-8) in RTL places on right side with +8 outward gap: x = 300 + 8 = 308.
    expect(rtl[1], const NvAccessoryRect(308, 190, 50, 30));
    // Trailing (+10) in RTL places on left side with -10 outward gap: x = 100 - 40 - 10 = 50.
    expect(rtl[2], const NvAccessoryRect(50, 160, 40, 20));

    // Preview fallback to menu when previewRect is absent; viewport clamping at top-left.
    final fallback = nvComputeAccessoryRects(
      <NvContextMenuAccessory>[
        const NvContextMenuAccessory(
          nodeId: 12,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.top,
          alignment: NvAccessoryAlignment.start,
          offsetX: -500,
          offsetY: -500,
        ),
      ],
      const <({double width, double height})>[],
      menuRect: menu,
      viewport: viewport,
      viewportMargin: 12,
    );
    expect(fallback.single, const NvAccessoryRect(12, 12, 120, 36));
  });
}
