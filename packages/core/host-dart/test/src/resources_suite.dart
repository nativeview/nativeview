import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runCoreResources(Check c) {
  // BoxShadows round-trip & validation.
  final shadowsBytes = encodeBoxShadows(const <NvBoxShadow>[
    NvBoxShadow(offsetX: 2, offsetY: 4, blurRadius: 8, spreadRadius: 1, color: 0x80112233),
    NvBoxShadow(offsetX: -1, offsetY: 0, blurRadius: 6, spreadRadius: -2, color: 0xFF445566, inset: true),
  ]);
  final shadows = NvBoxShadowsView.tryDecode(shadowsBytes);
  c.that(shadows != null, 'box_shadows decodes valid payload');
  if (shadows != null) {
    c.eq(shadows.length, 2, 'box_shadows length');
    c.eq(shadows.offsetX(0), 2.0, 'shadow 0 offsetX');
    c.eq(shadows.offsetY(0), 4.0, 'shadow 0 offsetY');
    c.eq(shadows.blurRadius(0), 8.0, 'shadow 0 blur');
    c.eq(shadows.spreadRadius(0), 1.0, 'shadow 0 spread');
    c.eq(shadows.color(0), 0x80112233, 'shadow 0 color');
    c.that(!shadows.inset(0), 'shadow 0 outer');
    c.eq(shadows.offsetX(1), -1.0, 'shadow 1 offsetX');
    c.eq(shadows.spreadRadius(1), -2.0, 'shadow 1 spread');
    c.eq(shadows.color(1), 0xFF445566, 'shadow 1 color');
    c.that(shadows.inset(1), 'shadow 1 inset');
  }
  c.that(NvBoxShadowsView.tryDecode(Uint8List(0)) == null, 'box_shadows rejects empty');
  c.that(NvBoxShadowsView.tryDecode(Uint8List(3)) == null, 'box_shadows rejects unaligned');
  c.that(NvBoxShadowsView.tryDecode(Uint8List.fromList([...shadowsBytes, 0, 0, 0, 0])) == null,
      'box_shadows rejects trailing words');
  // Negative blur rejected.
  final negBlur = encodeBoxShadows(const [NvBoxShadow(blurRadius: -1, color: 0xFF000000)]);
  c.that(NvBoxShadowsView.tryDecode(negBlur) == null, 'box_shadows rejects negative blur');
  // NaN offset rejected.
  final nanOff = encodeBoxShadows(const [NvBoxShadow(offsetX: double.nan, color: 0xFF000000)]);
  c.that(NvBoxShadowsView.tryDecode(nanOff) == null, 'box_shadows rejects NaN');
  // Invalid inset flag (>1) rejected.
  final badInset = Uint8List.fromList(shadowsBytes);
  ByteData.sublistView(badInset).setUint32(24, 2, Endian.little);
  c.that(NvBoxShadowsView.tryDecode(badInset) == null, 'box_shadows rejects inset > 1');

  // CSS Backgrounds 3 §7.2 shape: sharp corners stay sharp under positive spread.
  final sharp = nvBoxShadowShape(
      offsetX: 0, offsetY: 0, spreadRadius: 6, inset: false, width: 100, height: 50, radius: 0);
  c.eq(sharp.radius, 0.0, 'sharp corner stays sharp with spread');
  c.eq(sharp.width, 112.0, 'spread expands width');
  final rounded = nvBoxShadowShape(
      offsetX: 3, offsetY: 4, spreadRadius: 5, inset: false, width: 100, height: 50, radius: 10);
  c.eq(rounded.x, -2.0, 'outer shape x');
  c.eq(rounded.y, -1.0, 'outer shape y');
  c.eq(rounded.radius, 15.0, 'rounded corner grows linearly when r >= spread');

  // BackgroundFill Solid / Linear / Radial round-trip & validation.
  final solid = NvBackgroundFillView.tryDecode(encodeSolidBackgroundFill(0xFFAA5500));
  c.that(solid != null && solid.kind == NvBackgroundFillKind.solid && solid.solidColor == 0xFFAA5500,
      'background_fill solid round-trip');

  final wide = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.displayP3, 1.0, 0.25, 0.0, 0.8));
  c.that(
    wide != null && wide.kind == NvBackgroundFillKind.wideSolid && wide.wideSpace == NvColorSpace.displayP3 && (wide.wideG - 0.25).abs() < 1e-5,
    'background_fill wideSolid round-trip',
  );
  final badWide = Uint8List.fromList(encodeWideSolidBackgroundFill(NvColorSpace.displayP3, 1.0, 0.0, 0.0, 1.5));
  c.that(NvBackgroundFillView.tryDecode(badWide) == null, 'background_fill wideSolid rejects alpha > 1');
  final negZeroWide = Uint8List.fromList(encodeWideSolidBackgroundFill(NvColorSpace.displayP3, 0.0, 0.0, 0.0, 1.0));
  ByteData.sublistView(negZeroWide).setUint32(8, 0x80000000, Endian.little);
  c.that(NvBackgroundFillView.tryDecode(negZeroWide) == null, 'background_fill wideSolid rejects -0.0');

  // Rec.2020 -> extended-sRGB transfer + D65 matrix conversion (Finding #3).
  final rec2020Red = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.rec2020, 1.0, 0.0, 0.0, 0.9))!;
  final rec2020RedCh = wideSolidToHostChannels(rec2020Red);
  c.that(!rec2020RedCh.isDisplayP3, 'rec2020 outputs extended-sRGB');
  c.that((rec2020RedCh.r - 1.24822).abs() < 1e-4, 'rec2020 red r > 1 in extended-sRGB');
  c.that((rec2020RedCh.g - (-0.38791)).abs() < 1e-4, 'rec2020 red g < 0 in extended-sRGB');
  c.that((rec2020RedCh.b - (-0.14351)).abs() < 1e-4, 'rec2020 red b < 0 in extended-sRGB');
  c.that((rec2020RedCh.a - 0.9).abs() < 1e-5, 'rec2020 preserves alpha');
  final rec2020Green = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.rec2020, 0.0, 1.0, 0.0, 1.0))!;
  final rec2020GreenCh = wideSolidToHostChannels(rec2020Green);
  c.that((rec2020GreenCh.r - (-0.79037)).abs() < 1e-4 && (rec2020GreenCh.g - 1.05630).abs() < 1e-4 && (rec2020GreenCh.b - (-0.35016)).abs() < 1e-4,
      'rec2020 green maps to exact extended-sRGB');
  final rec2020Blue = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.rec2020, 0.0, 0.0, 1.0, 1.0))!;
  final rec2020BlueCh = wideSolidToHostChannels(rec2020Blue);
  c.that((rec2020BlueCh.r - (-0.29921)).abs() < 1e-4 && (rec2020BlueCh.g - (-0.08864)).abs() < 1e-4 && (rec2020BlueCh.b - 1.05049).abs() < 1e-4,
      'rec2020 blue maps to exact extended-sRGB');
  final rec2020White = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.rec2020, 1.0, 1.0, 1.0, 1.0))!;
  final rec2020WhiteCh = wideSolidToHostChannels(rec2020White);
  c.that((rec2020WhiteCh.r - 1.0).abs() < 1e-4 && (rec2020WhiteCh.g - 1.0).abs() < 1e-4 && (rec2020WhiteCh.b - 1.0).abs() < 1e-4,
      'rec2020 white maps to sRGB white');
  final rec2020Gray = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.rec2020, 0.5, 0.5, 0.5, 1.0))!;
  final rec2020GrayCh = wideSolidToHostChannels(rec2020Gray);
  c.that((rec2020GrayCh.r - 0.54658).abs() < 1e-4 && (rec2020GrayCh.g - 0.54658).abs() < 1e-4,
      'rec2020 mid-gray applies BT.2020 EOTF -> sRGB OETF');
  final rec2020Hdr = NvBackgroundFillView.tryDecode(encodeWideSolidBackgroundFill(NvColorSpace.rec2020, 2.0, 0.5, 0.0, 1.0))!;
  final rec2020HdrCh = wideSolidToHostChannels(rec2020Hdr);
  c.that(rec2020HdrCh.r.isFinite && rec2020HdrCh.r > 2.0 && rec2020HdrCh.g.isFinite && rec2020HdrCh.b.isFinite,
      'rec2020 HDR channels remain finite extended-sRGB');

  final linear = NvBackgroundFillView.tryDecode(encodeLinearBackgroundFill(90, const [
    (1.0, 0xFF0000FF),
    (0.0, 0xFFFF0000),
  ]));
  c.that(linear != null && linear.kind == NvBackgroundFillKind.linear, 'background_fill linear decodes');
  if (linear != null) {
    final ep = linear.linearEndpoints(0, 0, 100, 200);
    c.that((ep.x0 - 0.0).abs() < 1e-3 && (ep.x1 - 100.0).abs() < 1e-3, 'linear 90deg left->right');
    c.that((ep.y0 - 100.0).abs() < 1e-3 && (ep.y1 - 100.0).abs() < 1e-3, 'linear 90deg mid y');
    final norm = linear.stops.normalized();
    c.eq(norm[0].$1, 0.0, 'unsorted stops normalize first');
    c.eq(norm[1].$1, 1.0, 'unsorted stops normalize second');
  }

  final radial = NvBackgroundFillView.tryDecode(encodeRadialBackgroundFill(0.25, 0.5, 1.0, const [
    (0.0, 0xFFFFFFFF),
    (1.0, 0xFF000000),
  ]));
  c.that(radial != null && radial.kind == NvBackgroundFillKind.radial, 'background_fill radial decodes');
  if (radial != null) {
    final g = radial.radialGeometry(10, 20, 200, 100);
    c.eq(g.cx, 60.0, 'radial cx');
    c.eq(g.cy, 70.0, 'radial cy');
    c.eq(g.rx, 100.0, 'radial rx');
    c.eq(g.ry, 50.0, 'radial ry');
  }

  final conic = NvBackgroundFillView.tryDecode(encodeConicBackgroundFill(0.25, 0.75, math.pi / 2, const [
    (0.0, 0xFF0000FF),
    (1.0, 0xFFFF0000),
  ]));
  c.that(conic != null && conic.kind == NvBackgroundFillKind.conic, 'background_fill conic decodes');
  if (conic != null) {
    final g = conic.conicGeometry(10, 20, 200, 100);
    c.eq(g.cx, 60.0, 'conic cx');
    c.eq(g.cy, 95.0, 'conic cy');
    c.that((g.startAngleRad - math.pi / 2).abs() < 1e-5, 'conic startAngleRad');
  }
  c.that(
    NvBackgroundFillView.tryDecode(encodeConicBackgroundFill(0.5, 0.5, 0.0, const [(0.0, 0xFFFFFFFF)])) == null,
    'conic rejects < 2 stops',
  );
  c.that(
    NvBackgroundFillView.tryDecode(encodeConicBackgroundFill(0.5, 0.5, 0.0, const [(0.8, 0xFF0000FF), (0.2, 0xFFFF0000)])) == null,
    'conic rejects unsorted stops',
  );

  // Malformed background_fill payloads rejected.
  final badTag = Uint8List(8);
  ByteData.sublistView(badTag).setUint32(0, 99, Endian.little);
  c.that(NvBackgroundFillView.tryDecode(badTag) == null, 'background_fill rejects unknown tag');
  final negRadius = encodeRadialBackgroundFill(0.5, 0.5, -1.0, const [(0.0, 0xFF000000)]);
  c.that(NvBackgroundFillView.tryDecode(negRadius) == null, 'background_fill rejects negative radial radius');
  final nanStop = encodeLinearBackgroundFill(0, const [(double.nan, 0xFF000000)]);
  c.that(NvBackgroundFillView.tryDecode(nanStop) == null, 'background_fill rejects NaN stop offset');

  // Stability of NvGradientStopsView.normalized() for >32 stops (where Dart Dual-Pivot Quicksort is unstable).
  final manyStops = <(double, int)>[
    (1.0, 0xFF999999), // forces unsorted path
    for (var i = 0; i < 48; i++) (0.5, 0xFF000000 | i),
    (0.0, 0xFF888888),
  ];
  final manyLinear = NvBackgroundFillView.tryDecode(encodeLinearBackgroundFill(0, manyStops))!;
  final normMany = manyLinear.stops.normalized();
  c.eq(normMany.length, 50, 'normalized length');
  c.eq(normMany.first.$2, 0xFF888888, '0.0 stop first');
  c.eq(normMany.last.$2, 0xFF999999, '1.0 stop last');
  for (var i = 0; i < 48; i++) {
    c.eq(normMany[i + 1].$2, 0xFF000000 | i, 'equal-offset stop $i preserves original order');
  }

  // FontVariations round-trip, canonical sorting, last-wins dedup, escaping, and strict validation.
  final fvBytes = encodeFontSettings(const [
    ('wght', 400.0),
    ('opsz', 24.0),
    ('wght', 650.0),
    ('slnt', -0.0),
    ('wdth', double.nan),
  ]);
  final fv = NvFontSettingsView.tryDecode(fvBytes);
  c.that(fv != null, 'font_variations decodes valid payload');
  if (fv != null) {
    c.eq(fv.length, 3, 'font_variations dedup + skip NaN');
    c.eq(fv.tag(0), 'opsz', 'sorted axis 0');
    c.eq(fv.value(0), 24.0, 'axis 0 value');
    c.eq(fv.tag(1), 'slnt', 'sorted axis 1');
    c.eq(fv.value(1), 0.0, '-0.0 canonicalized to +0.0');
    c.eq(fv.tag(2), 'wght', 'sorted axis 2');
    c.eq(fv.value(2), 650.0, 'duplicate axis keeps last value');
    c.eq(fv.toCssString(), '"opsz" 24, "slnt" 0, "wght" 650', 'CSS formatting');
  }
  final emptyFv = NvFontSettingsView.tryDecode(encodeFontSettings(const []));
  c.that(emptyFv != null && emptyFv.isEmpty && emptyFv.toCssString() == 'normal', 'empty font_variations -> normal');
  final trickyFv = NvFontSettingsView.tryDecode(encodeFontSettings(const [(r'a"\z', 1.0)]))!;
  c.eq(trickyFv.toCssString(), r'"a\"\\z" 1', 'CSS escapes quotes and backslashes');

  // Extreme finite float values must not throw UnsupportedError from double.truncate() (Finding #4).
  final extremeFv = NvFontSettingsView.tryDecode(encodeFontSettings(const [
    ('aaaa', 1e20),
    ('bbbb', -1e20),
    ('cccc', 1e7),
    ('dddd', 400.0),
    ('eeee', -0.0),
  ]))!;
  final extremeCss = extremeFv.toCssString();
  c.that(extremeCss.contains('"dddd" 400') && extremeCss.contains('"eeee" 0'), 'small integers format without decimal');
  c.that(extremeCss.contains('"aaaa" ') && extremeCss.contains('"bbbb" ') && extremeCss.contains('"cccc" '),
      'large finite values format without truncate overflow');

  // >32 unique axes cap at nvMaxFontSettings (32).
  final manyAxes = <(String, double)>[
    for (var i = 0; i < 33; i++)
      (String.fromCharCodes([0x61, 0x61, 0x61 + (i ~/ 26), 0x61 + (i % 26)]), i.toDouble()),
  ];
  final cappedFv = NvFontSettingsView.tryDecode(encodeFontSettings(manyAxes));
  c.that(cappedFv != null && cappedFv.length == nvMaxFontSettings, 'caps at 32 unique axes');

  // Strict rejection of malformed font_variations wire payloads.
  c.that(NvFontSettingsView.tryDecode(Uint8List(0)) == null, 'font_variations rejects empty bytes');
  c.that(NvFontSettingsView.tryDecode(Uint8List(6)) == null, 'font_variations rejects unaligned bytes');
  final negZeroFv = Uint8List.fromList(encodeFontSettings(const [('slnt', 0.0)]));
  ByteData.sublistView(negZeroFv).setUint32(8, 0x80000000, Endian.little);
  c.that(NvFontSettingsView.tryDecode(negZeroFv) == null, 'font_variations rejects -0.0');
  final dupFv = Uint8List(20);
  ByteData.sublistView(dupFv)
    ..setUint32(0, 2, Endian.little)
    ..setUint32(4, 0x77676874, Endian.little)
    ..setFloat32(8, 400.0, Endian.little)
    ..setUint32(12, 0x77676874, Endian.little)
    ..setFloat32(16, 700.0, Endian.little);
  c.that(NvFontSettingsView.tryDecode(dupFv) == null, 'font_variations rejects duplicate tags');
  final unsortedFv = Uint8List(20);
  ByteData.sublistView(unsortedFv)
    ..setUint32(0, 2, Endian.little)
    ..setUint32(4, 0x77676874, Endian.little)
    ..setFloat32(8, 400.0, Endian.little)
    ..setUint32(12, 0x6F70737A, Endian.little)
    ..setFloat32(16, 16.0, Endian.little);
  c.that(NvFontSettingsView.tryDecode(unsortedFv) == null, 'font_variations rejects unsorted tags');
  final nonAsciiFv = Uint8List(12);
  ByteData.sublistView(nonAsciiFv)
    ..setUint32(0, 1, Endian.little)
    ..setUint32(4, 0x1F616263, Endian.little)
    ..setFloat32(8, 1.0, Endian.little);
  c.that(NvFontSettingsView.tryDecode(nonAsciiFv) == null, 'font_variations rejects non-ASCII tag');
  final nanFv = Uint8List(12);
  ByteData.sublistView(nanFv)
    ..setUint32(0, 1, Endian.little)
    ..setUint32(4, 0x77676874, Endian.little)
    ..setFloat32(8, double.nan, Endian.little);
  c.that(NvFontSettingsView.tryDecode(nanFv) == null, 'font_variations rejects NaN value');

  // TextRes (`nv.res.text`) round-trip, zero-copy view, and strict validation.
  for (final s in const ['', 'a', 'ab', 'abc', 'abcd', 'JetBrains Mono, monospace', '日本語🚀']) {
    final enc = encodeTextRes(s);
    c.eq(enc.length & 3, 0, 'text_res 4-byte aligned');
    final slice = tryDecodeTextResBytes(enc);
    c.that(slice != null && slice.offsetInBytes == enc.offsetInBytes + 4, 'text_res zero-copy slice offset');
    c.eq(tryDecodeTextRes(enc), s, 'text_res round-trip');
    if (slice != null && slice.isNotEmpty) {
      final orig = enc[4];
      enc[4] = orig ^ 1;
      c.eq(slice[0], enc[4], 'text_res slice aliases input bytes zero-copy');
      enc[4] = orig;
    }
  }
  c.that(tryDecodeTextRes(Uint8List(0)) == null, 'text_res rejects empty');
  c.that(tryDecodeTextRes(Uint8List.fromList([1, 0, 0, 0, 0x61])) == null, 'text_res rejects unaligned');
  c.that(tryDecodeTextRes(Uint8List.fromList([8, 0, 0, 0, 0x61, 0x62, 0x63, 0x64])) == null, 'text_res rejects lying length');
  c.that(tryDecodeTextRes(Uint8List.fromList([0, 0, 0, 0, 0, 0, 0, 0])) == null, 'text_res rejects trailing word');
  c.that(tryDecodeTextRes(Uint8List.fromList([1, 0, 0, 0, 0x61, 0xFF, 0, 0])) == null, 'text_res rejects nonzero pad');
  c.that(tryDecodeTextRes(Uint8List.fromList([1, 0, 0, 0, 0x80, 0, 0, 0])) == null, 'text_res rejects invalid utf8');
  c.that(tryDecodeTextRes(Uint8List.fromList([2, 0, 0, 0, 0xC0, 0xAF, 0, 0])) == null, 'text_res rejects overlong utf8');
  final hugeText = Uint8List(4 + nvResTextMaxBytes + 4);
  ByteData.sublistView(hugeText, 0, 4).setUint32(0, nvResTextMaxBytes + 1, Endian.little);
  c.that(tryDecodeTextRes(hugeText) == null, 'text_res rejects oversized');
}
