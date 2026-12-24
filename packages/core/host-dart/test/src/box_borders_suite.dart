import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

Uint8List _words(List<int> ws) {
  final out = Uint8List(ws.length * 4);
  final bd = ByteData.sublistView(out);
  for (var i = 0; i < ws.length; i++) {
    bd.setUint32(i * 4, ws[i], Endian.little);
  }
  return out;
}

int _fbits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

void runBoxBorders(Check c) {
  final flags = (0x0B << nvBoxBordersSideWidthShift) |
      (0x0D << nvBoxBordersSideColorShift) |
      (0x0E << nvBoxBordersSideStyleShift) |
      nvBoxBordersFlagLogicalInline |
      (NvBorderStyle.none << (nvBoxBordersStyleBitsShift + 3)) |
      (NvBorderStyle.dashed << (nvBoxBordersStyleBitsShift + 6)) |
      (NvBorderStyle.dotted << (nvBoxBordersStyleBitsShift + 9));
  final dec = NvBoxBordersView.tryDecode(_words(<int>[
    flags,
    _fbits(2.0), _fbits(3.0), 0, _fbits(6.0),
    0xFF0000FF, 0, 0xFF00FF00, 0xFFFF0000,
  ]));
  c.that(dec != null, 'box_borders decodes per-side logical payload');
  if (dec != null) {
    final ltr = NvBoxBordersView.resolve(
      baseWidth: 1.0, baseColor: 0xFFFFFFFF, baseStyle: NvBorderStyle.solid, borders: dec, isRtl: false,
    );
    c.eq(ltr.top.width, 2.0, 'ltr top width');
    c.eq(ltr.right.width, 0.0, 'ltr right suppressed');
    c.eq(ltr.right.style, NvBorderStyle.none, 'ltr right none');
    c.eq(ltr.bottom.width, 1.0, 'ltr bottom inherited');
    c.eq(ltr.bottom.style, NvBorderStyle.dashed, 'ltr bottom dashed');
    c.eq(ltr.left.width, 6.0, 'ltr left width');
    c.eq(ltr.left.style, NvBorderStyle.dotted, 'ltr left dotted');

    final rtl = NvBoxBordersView.resolve(
      baseWidth: 1.0, baseColor: 0xFFFFFFFF, baseStyle: NvBorderStyle.solid, borders: dec, isRtl: true,
    );
    c.eq(rtl.right.width, 6.0, 'rtl right gets inline-start');
    c.eq(rtl.right.style, NvBorderStyle.dotted, 'rtl right dotted');
    c.eq(rtl.left.width, 0.0, 'rtl left gets inline-end none');
  }

  final rFlags = nvBoxBordersFlagRingWidth |
      nvBoxBordersFlagRingColor |
      nvBoxBordersFlagRingOffsetWidth |
      nvBoxBordersFlagRingOffsetColor |
      nvBoxBordersFlagRingInsetSet |
      nvBoxBordersFlagRingInset |
      nvBoxBordersFlagHasSemanticSlots;
  final ringDec = NvBoxBordersView.tryDecode(_words(<int>[
    rFlags, _fbits(3.0), 0xFF3B82F6, _fbits(2.0), 0xFFFFFFFF, 0x007F007F, 0x007F007F, 0x00010000,
  ]));
  c.that(ringDec != null, 'box_borders decodes ring with semantic slots');
  if (ringDec != null) {
    final res = NvBoxBordersView.resolve(
      baseWidth: 0.0, baseColor: 0, baseStyle: NvBorderStyle.solid, borders: ringDec,
    );
    c.that(res.hasVisibleRing, 'ring visible');
    c.eq(res.ring!.width, 3.0, 'ring width');
    c.eq(res.ring!.color, 0xFF3B82F6, 'ring color');
    c.eq(res.ring!.offsetWidth, 2.0, 'ring offset width');
    c.eq(res.ring!.offsetColor, 0xFFFFFFFF, 'ring offset color');
    c.that(res.ring!.inset, 'ring inset');
    c.eq(res.ring!.outsetExtent, 0.0, 'inset ring outset 0');
  }

  c.that(NvBoxBordersView.tryDecode(Uint8List(0)) == null, 'reject empty');
  c.that(NvBoxBordersView.tryDecode(Uint8List(5)) == null, 'reject unaligned');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0])) == null, 'reject no sections');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingInset, _fbits(2.0), 0, 0, 0])) == null, 'reject inset without inset_set');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagLogicalInline, _fbits(2.0), 0, 0, 0])) == null, 'reject logical without sides');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[(1 << nvBoxBordersSideStyleShift) | (5 << nvBoxBordersStyleBitsShift), 0, 0, 0, 0, 0, 0, 0, 0])) == null, 'reject style > 4');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth, _fbits(double.nan), 0, 0, 0])) == null, 'reject NaN');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth, _fbits(-1.0), 0, 0, 0])) == null, 'reject negative');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth, 0x80000000, 0, 0, 0])) == null, 'reject -0.0');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth, _fbits(2.0), 0, 0, 0, 0])) == null, 'reject trailing word');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagHasSemanticSlots, _fbits(2.0), 0, 0, 0, 0x007F007F, 0x007F007F, 0x007F007F])) == null, 'reject empty semantic section');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagHasSemanticSlots, _fbits(2.0), 0, 0, 0, 0x007F007F, 0x007F007F, 0x007F0000])) == null, 'reject orphan semantic slot role 0');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingColor | nvBoxBordersFlagHasSemanticSlots, _fbits(2.0), 0xFF3B82F6, 0, 0, 0x007F007F, 0x007F007F, 0x007F0000 | nvSemanticColorCount])) == null, 'reject out-of-range semantic role');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingColor | nvBoxBordersFlagHasSemanticSlots, _fbits(2.0), 0xFF3B82F6, 0, 0, 0x007F007F, 0x007F007F, 0x007F8002])) == null, 'reject upper byte without alpha flag');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingColor | nvBoxBordersFlagHasSemanticSlots, _fbits(2.0), 0xFF3B82F6, 0, 0, 0x007F007F, 0x007F007F, 0x007F8082])) != null, 'accept alpha-modulated semantic slot');
  final dot = NvResolvedBoxBorders.dashPattern(NvBorderStyle.dotted, 4.0);
  c.that(dot != null && (dot[0] - 0.01).abs() < 1e-5 && (dot[1] - 8.0).abs() < 1e-5, 'dotted dash pattern');
  c.that((NvResolvedBoxBorders.doubleBorderMinWidth - 1.5).abs() < 1e-5, 'double border min width');
}
