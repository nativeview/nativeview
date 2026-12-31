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

  // Trailing 3-word DashPattern decoding (dash-only + combined with ring & semantic slots).
  const dashMeta = nvStrokeCapRound | (nvDashAlignEven << nvBoxBordersDashAlignShift);
  final dashOnly = NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(8.0), _fbits(4.0), dashMeta]));
  c.that(dashOnly != null && dashOnly.hasDash && !dashOnly.hasSides && !dashOnly.hasRing, 'decode dash-only');
  if (dashOnly != null) {
    final dp = dashOnly.dash;
    c.that(dp == const NvDashPattern(on: 8.0, off: 4.0, cap: nvStrokeCapRound, align: nvDashAlignEven), 'dash fields');
    final res = NvBoxBordersView.resolve(
      baseWidth: 2.0, baseColor: 0xFF000000, baseStyle: NvBorderStyle.dashed, borders: dashOnly,
    );
    c.that(res.dash == dp, 'resolved propagates dash');
    c.that((res.uniformWidth - 2.0).abs() < 1e-5, 'uniformWidth');
  }
  final ringSemDash = NvBoxBordersView.tryDecode(_words(<int>[
    rFlags, _fbits(3.0), 0xFF3B82F6, _fbits(2.0), 0xFFFFFFFF,
    0x007F007F, 0x007F007F, 0x00010000,
    _fbits(6.0), _fbits(3.0), nvStrokeCapSquare,
  ]));
  c.that(ringSemDash != null && ringSemDash.hasRing && ringSemDash.hasDash && ringSemDash.dash!.cap == nvStrokeCapSquare,
      'ring + semantic + dash');

  // Reject malformed dash payloads.
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, 0x80000000, _fbits(4.0), 0])) == null, 'reject -0.0 dash on');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(4.0), 0x80000000, 0])) == null, 'reject -0.0 dash off');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(0.0), _fbits(0.0), 0])) == null, 'reject zero dash period');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(4.0), _fbits(4.0), 3])) == null, 'reject cap > 2');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(4.0), _fbits(4.0), 1 << 3])) == null, 'reject unknown meta bit');

  // resolveDashPattern & rrectPerimeter.
  c.that(NvResolvedBoxBorders.resolveDashPattern(NvBorderStyle.solid, 2.0, 400.0) == null, 'solid -> null');
  final roundEven = NvResolvedBoxBorders.resolveDashPattern(
    NvBorderStyle.dashed,
    2.0,
    200.0,
    const NvDashPattern(on: 10.0, off: 6.0, cap: nvStrokeCapRound, align: nvDashAlignEven),
  );
  c.that(roundEven != null && roundEven.cap == nvStrokeCapRound, 'round even resolved');
  if (roundEven != null) {
    final p = roundEven.on + roundEven.off;
    c.that((200.0 / p - (200.0 / p).round()).abs() < 1e-4, 'even divides perimeter');
    c.that((roundEven.on - (10.0 * (p / 16.0) - 2.0)).abs() < 1e-4, 'round cap compensation preserves period');
  }
  final shortRound = NvResolvedBoxBorders.resolveDashPattern(
    NvBorderStyle.dashed,
    4.0,
    200.0,
    const NvDashPattern(on: 2.0, off: 6.0, cap: nvStrokeCapRound, align: nvDashAlignRaw),
  );
  c.that(shortRound != null && shortRound.on == 0.0 && (shortRound.off - 8.0).abs() < 1e-4, 'short round preserves period');
  c.that(
    NvResolvedBoxBorders.resolveDashPattern(
      NvBorderStyle.dashed, 2.0, 200.0, const NvDashPattern(on: 8.0, off: 0.0),
    ) == null,
    'zero off -> null solid',
  );
  final clamped = NvResolvedBoxBorders.resolveDashPattern(
    NvBorderStyle.dashed, 2.0, 200.0, const NvDashPattern(on: 10.0, off: 6.0, cap: 99, align: -1),
  );
  c.that(
    clamped != null && clamped.cap == nvStrokeCapButt && (clamped.on - 10.0).abs() < 1e-4 && (clamped.off - 6.0).abs() < 1e-4,
    'invalid cap/align defensively clamped to butt/raw',
  );
  c.that((NvResolvedBoxBorders.rrectPerimeter(100.0, 50.0, 0.0) - 300.0).abs() < 1e-3, 'sharp rect perimeter');
  c.that((NvResolvedBoxBorders.rrectPerimeter(100.0, 100.0, 50.0) - 100.0 * 3.141592653589793).abs() < 1e-2, 'circle perimeter');
  final circ16 = NvResolvedBoxBorders.rrectPerimeter(120.0, 80.0, 16.0, continuous: false);
  final cont16 = NvResolvedBoxBorders.rrectPerimeter(120.0, 80.0, 16.0, continuous: true);
  c.that(cont16 > circ16 - 5.0 && cont16 < 400.0, 'continuous squircle perimeter near circular and below sharp rect');
  c.that(NvResolvedBoxBorders.rrectPerimeter(0.0, 50.0, 10.0) == 0.0, 'degenerate perimeter 0');

  // EdgeStripe (trailing 2 words) + full 21-word max payload + flat-clip predicate.
  const stripeMeta = (nvEdgeStripeSideStart << nvBoxBordersStripeSideShift) |
      (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift) |
      (300 << nvBoxBordersStripeWidthShift);
  final stripeOnly = NvBoxBordersView.tryDecode(_words(<int>[0, 0xFFEB6325, stripeMeta]));
  c.that(
    stripeOnly != null && stripeOnly.hasStripe && !stripeOnly.hasSides && !stripeOnly.hasRing && !stripeOnly.hasDash,
    'decode stripe-only',
  );
  if (stripeOnly != null) {
    final s = stripeOnly.stripe!;
    c.eq(s.side, nvEdgeStripeSideStart, 'stripe side');
    c.eq(s.width, 3.0, 'stripe exact 3.0px');
    c.eq(s.color, 0xFFEB6325, 'stripe rgba');
    final ltr = NvBoxBordersView.resolve(
      baseWidth: 0.0, baseColor: 0, baseStyle: NvBorderStyle.solid, borders: stripeOnly, isRtl: false,
    );
    c.that(ltr.hasVisibleStripe && ltr.stripe!.side == 3 && ltr.stripe!.width == 3.0, 'ltr start stripe -> left(3)');
    final rtl = NvBoxBordersView.resolve(
      baseWidth: 0.0, baseColor: 0, baseStyle: NvBorderStyle.solid, borders: stripeOnly, isRtl: true,
    );
    c.that(rtl.hasVisibleStripe && rtl.stripe!.side == 1, 'rtl start stripe -> right(1)');
  }

  // Alpha-0 clear sentinel decodes on wire but resolves to absent stripe.
  const clearMeta = (nvEdgeStripeSideTop << nvBoxBordersStripeSideShift) |
      (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift) |
      (1 << nvBoxBordersStripeWidthShift);
  final clearStripe = NvBoxBordersView.tryDecode(_words(<int>[0, 0x00000000, clearMeta]));
  c.that(clearStripe != null && clearStripe.hasStripe, 'clear sentinel decodes');
  if (clearStripe != null) {
    final res = NvBoxBordersView.resolve(
      baseWidth: 0.0, baseColor: 0, baseStyle: NvBorderStyle.solid, borders: clearStripe,
    );
    c.that(res.stripe == null && !res.hasVisibleStripe, 'alpha-0 stripe resolves absent');
  }

  // Full 21-word max payload: header(1) + sides(8) + ring(4) + semantic(3) + dash(3) + stripe(2).
  final maxFlags = (0x01 << nvBoxBordersSideWidthShift) |
      (0x01 << nvBoxBordersSideColorShift) |
      nvBoxBordersFlagRingWidth |
      nvBoxBordersFlagHasSemanticSlots;
  const leftMeta = (nvEdgeStripeSideLeft << nvBoxBordersStripeSideShift) |
      (0 << nvBoxBordersStripeSemShift) |
      (400 << nvBoxBordersStripeWidthShift);
  final maxWords = <int>[
    maxFlags,
    _fbits(2.0), 0, 0, 0, 0xFF112233, 0, 0, 0,
    _fbits(3.0), 0, 0, 0,
    0x007F0001, 0x007F007F, 0x007F007F,
    _fbits(10.0), _fbits(5.0), nvStrokeCapSquare,
    0xFFAA5500, leftMeta,
  ];
  c.eq(maxWords.length, nvBoxBordersMaxWords, 'max payload == 21 words');
  final maxDec = NvBoxBordersView.tryDecode(_words(maxWords));
  c.that(
    maxDec != null && maxDec.hasDash && maxDec.hasStripe && maxDec.stripe!.width == 4.0 && maxDec.stripe!.semanticRole == 0,
    'full 21-word payload',
  );

  // Strict stripe rejection cases.
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, 0])) == null, 'reject extra=1');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(4.0), _fbits(4.0), 0, 0])) == null, 'reject extra=4');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, _fbits(4.0), _fbits(4.0), 0, 0xFF000000, stripeMeta, 0])) == null, 'reject extra=6');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, 0xFF000000, (6 << nvBoxBordersStripeSideShift) | (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift) | (400 << nvBoxBordersStripeWidthShift)])) == null, 'reject side > 5');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, 0xFF000000, stripeMeta | (1 << 27)])) == null, 'reject reserved stripe bit');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, 0xFF000000, (nvSemanticColorCount << nvBoxBordersStripeSemShift) | (400 << nvBoxBordersStripeWidthShift)])) == null, 'reject out-of-range stripe sem');
  c.that(NvBoxBordersView.tryDecode(_words(<int>[0, 0xFF000000, nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift])) == null, 'reject width_hundredths == 0');

  // Universal flat-clip predicate (isolated 1-sided, followCurve, opposite-sided, L-corner, spinner).
  final topOnly = NvBoxBordersView.tryDecode(_words(<int>[
    (0x01 << nvBoxBordersSideWidthShift) | (0x01 << nvBoxBordersSideColorShift),
    _fbits(4.0), 0, 0, 0, 0xFF2563EB, 0, 0, 0,
  ]));
  final flatTop = NvBoxBordersView.resolve(
    baseWidth: 0.0, baseColor: 0, baseStyle: NvBorderStyle.solid, borders: topOnly,
  );
  c.that(!flatTop.followCurve && flatTop.isFlatClippedSide(0) && flatTop.hasAnyFlatClippedSide, 'isolated top flat-clipped');
  final curvedTop = NvBoxBordersView.resolve(
    baseWidth: 0.0, baseColor: 0, baseStyle: NvBorderStyle.solid, borders: topOnly, followCurve: true,
  );
  c.that(curvedTop.followCurve && !curvedTop.isFlatClippedSide(0) && !curvedTop.hasAnyFlatClippedSide, 'followCurve disables flat-clip');

  final spinner = NvBoxBordersView.tryDecode(_words(<int>[
    0x01 << nvBoxBordersSideColorShift, 0, 0, 0, 0, 0xFFEB6325, 0, 0, 0,
  ]));
  final spinRes = NvBoxBordersView.resolve(
    baseWidth: 2.0, baseColor: 0x00000000, baseStyle: NvBorderStyle.solid, borders: spinner,
  );
  c.that(spinRes.sidePresent(0) && spinRes.sidePresent(1) && spinRes.sidePresent(2) && spinRes.sidePresent(3), 'spinner all sides present');
  c.that(!spinRes.isFlatClippedSide(0) && !spinRes.hasAnyFlatClippedSide, 'transparent-track spinner stays curved');
}
