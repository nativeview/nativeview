import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:test/test.dart';

void main() {
  test('ContextMenuSpec v3 roundtrip, submenus, preview, icon styling, and validation', () {
    const spec = NvContextMenuSpec(
      title: 'Card',
      preferredElementSize: NvMenuElementSize.medium,
      preview: NvContextMenuPreviewConfig(
        customNodeId: 12,
        targetNodeId: 15,
        width: 240,
        height: 160,
        borderRadius: 12,
        backgroundColor: 0xFF1E293B,
        commitStyle: NvPreviewCommitStyle.pop,
        sizeMode: NvPreviewSize.stretch,
      ),
      accessories: <NvContextMenuAccessory>[
        NvContextMenuAccessory(
          nodeId: 13,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.auto,
          alignment: NvAccessoryAlignment.stretchTarget,
          offsetX: 0,
          offsetY: -12,
          interactive: true,
          transition: NvAccessoryTransition.slide,
          transitionDelayMs: 120,
        ),
        NvContextMenuAccessory(
          nodeId: 14,
          location: NvAccessoryLocation.menu,
          edge: NvAccessoryEdge.bottom,
          alignment: NvAccessoryAlignment.stretchScreen,
          offsetX: -4,
          offsetY: 8,
          interactive: false,
          transition: NvAccessoryTransition.fade,
          transitionDelayMs: 1000,
        ),
      ],
      items: <NvContextMenuItem>[
        NvContextMenuItem.action(
          id: 1,
          title: 'Pin',
          subtitle: 'Keep at top',
          icon: 'pin',
          iconColor: 0xFFEB6325,
          iconRendering: NvMenuIconRenderingMode.hierarchical,
          attributes: nvActionAttrKeepsPresented,
          state: NvMenuItemState.on,
        ),
        NvContextMenuItem.submenu(
          id: 10,
          title: 'Sort',
          iconColor: 0,
          iconRendering: NvMenuIconRenderingMode.multicolor,
          options: nvSubmenuOptDisplayInline | nvSubmenuOptSingleSelection,
          preferredElementSize: NvMenuElementSize.small,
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
    expect(decoded.preferredElementSize, NvMenuElementSize.medium);
    expect(decoded.preview?.targetNodeId, 15);
    expect(decoded.preview?.backgroundColor, 0xFF1E293B);
    expect(decoded.preview?.sizeMode, NvPreviewSize.stretch);
    expect(decoded.accessories.length, 2);
    expect(decoded.accessories[0].edge, NvAccessoryEdge.auto);
    expect(decoded.accessories[0].alignment, NvAccessoryAlignment.stretchTarget);
    expect(decoded.accessories[0].transition, NvAccessoryTransition.slide);
    expect(decoded.accessories[0].transitionDelayMs, 120);
    expect(decoded.accessories[1].alignment, NvAccessoryAlignment.stretchScreen);
    expect(decoded.accessories[1].transition, NvAccessoryTransition.fade);
    expect(decoded.accessories[1].transitionDelayMs, 1000);
    expect(decoded.items[0].iconColor, 0xFFEB6325);
    expect(decoded.items[0].iconRendering, NvMenuIconRenderingMode.hierarchical);
    expect(decoded.items[1].preferredElementSize, NvMenuElementSize.small);
    expect(decoded.items[1].iconColor, 0);
    expect(decoded.items[1].iconRendering, NvMenuIconRenderingMode.multicolor);

    final badVer = bytes.sublist(0);
    badVer[0] = 2;
    expect(NvContextMenuCodec.decodeSpec(badVer), isNull);

    final badBgFlag = bytes.sublist(0);
    badBgFlag[4] = nvSpecFlagHasPreviewBgColor | nvSpecFlagHasAccessories;
    expect(NvContextMenuCodec.decodeSpec(badBgFlag), isNull);

    final badCount = bytes.sublist(0);
    badCount[8] = 0;
    expect(NvContextMenuCodec.decodeSpec(badCount), isNull);

    final badBits = bytes.sublist(0);
    badBits[(nvContextMenuSpecHeaderWords + 1) * 4 + 3] |= 0x02;
    expect(NvContextMenuCodec.decodeSpec(badBits), isNull);

    expect(
      NvContextMenuCodec.encodeSpec(const NvContextMenuSpec(
        accessories: <NvContextMenuAccessory>[
          NvContextMenuAccessory(nodeId: 13, transitionDelayMs: 1001),
        ],
      )),
      isNull,
    );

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

  test('nvComputeAccessoryRects anchors, aligns, auto-flips, stretches, mirrors RTL, stacks, and clamps', () {
    const preview = NvAccessoryRect(100, 120, 200, 100);
    const menu = NvAccessoryRect(100, 240, 220, 180);
    const viewport = NvAccessoryRect(0, 0, 400, 500);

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
    expect(ltr[0], const NvAccessoryRect(140, 72, 120, 36));
    expect(ltr[1], const NvAccessoryRect(100, 34, 80, 30));
    expect(ltr[2], const NvAccessoryRect(216, 428, 100, 32));
    expect(ltr[3], const NvAccessoryRect(302, 150, 90, 40));

    // Auto edge flip + stretchTarget + stretchScreen.
    final autoOut = nvComputeAccessoryRects(
      const <NvContextMenuAccessory>[
        NvContextMenuAccessory(
          nodeId: 20,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.auto,
          alignment: NvAccessoryAlignment.stretchTarget,
          offsetY: 8,
        ),
        NvContextMenuAccessory(
          nodeId: 21,
          location: NvAccessoryLocation.menu,
          edge: NvAccessoryEdge.auto,
          alignment: NvAccessoryAlignment.stretchScreen,
          offsetY: -8,
        ),
        NvContextMenuAccessory(
          nodeId: 22,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.trailing,
          alignment: NvAccessoryAlignment.stretchTarget,
          offsetX: 10,
        ),
      ],
      const <({double width, double height})>[
        (width: 80, height: 30),
        (width: 80, height: 32),
        (width: 40, height: 20),
      ],
      previewRect: const NvAccessoryRect(100, 20, 200, 80),
      menuRect: const NvAccessoryRect(100, 320, 220, 150),
      viewport: viewport,
      viewportMargin: 8,
    );
    expect(autoOut[0], const NvAccessoryRect(100, 108, 200, 30));
    expect(autoOut[1], const NvAccessoryRect(8, 280, 384, 32));
    expect(autoOut[2], const NvAccessoryRect(310, 20, 40, 80));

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
    expect(rtl[0], const NvAccessoryRect(240, 96, 60, 24));
    expect(rtl[1], const NvAccessoryRect(308, 190, 50, 30));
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
