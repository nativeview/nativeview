import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

/// `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payloads ([encodeHostEnvironment]): the little-endian
/// `host_toolkit: u32`, `table_count: u32` header and `u64` keys the runtime parses
/// (`nativeview_abi::HostEnvironmentRef`), identical on the Dart VM and on Dart-web.
void runHostEnvironment(Check c) {
  c.eq(nvHostEnvironmentHeaderBytes, 8, 'header is u32 toolkit + u32 count');
  c.eq(nvHostToolkitFlutter, 10, 'NV_HOST_TOOLKIT_FLUTTER');

  c.listEq(encodeHostEnvironment(nvHostToolkitFlutter, const <Key64>[]), <int>[10, 0, 0, 0, 0, 0, 0, 0],
      'toolkit only, no tables');

  // Both key halves round-trip exactly, including a high half above 2^31 (no JS sign loss).
  final payload = encodeHostEnvironment(
      nvHostToolkitFlutter, const <Key64>[Key64(0x04030201, 0x08070605), Key64(0xB7D416FF, 0xCF4C6425)]);
  c.listEq(payload, <int>[
    10, 0, 0, 0, 2, 0, 0, 0, //
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, //
    0xFF, 0x16, 0xD4, 0xB7, 0x25, 0x64, 0x4C, 0xCF,
  ], 'header + LE u64 keys in order');
  final r = BinReader(payload);
  c.eq(r.u32(), nvHostToolkitFlutter, 'decoded toolkit');
  c.eq(r.u32(), 2, 'decoded count');
  c.eq(r.u64(), const Key64(0x04030201, 0x08070605), 'decoded key 0');
  c.eq(r.u64(), const Key64(0xB7D416FF, 0xCF4C6425), 'decoded key 1');
  c.that(r.isAtEnd, 'no trailing bytes');

  // Every toolkit id fits the u32 header field.
  for (final toolkit in const <int>[nvHostToolkitSkia, nvHostToolkitAppkit, nvHostToolkitHeadless]) {
    c.eq(BinReader(encodeHostEnvironment(toolkit, const <Key64>[])).u32(), toolkit, 'toolkit $toolkit');
  }

  // Keys past NV_HOST_ENVIRONMENT_MAX_TABLES are dropped (the runtime rejects larger counts).
  final keys = List<Key64>.generate(nvHostEnvironmentMaxTables + 5, (i) => Key64(i + 1, i));
  final capped = encodeHostEnvironment(nvHostToolkitFlutter, keys);
  c.eq(capped.length, nvHostEnvironmentHeaderBytes + nvHostEnvironmentMaxTables * 8, 'capped length');
  final cr = BinReader(capped)..u32();
  c.eq(cr.u32(), nvHostEnvironmentMaxTables, 'capped count');
  c.eq(Key64.readLE(capped, nvHostEnvironmentHeaderBytes + (nvHostEnvironmentMaxTables - 1) * 8),
      keys[nvHostEnvironmentMaxTables - 1], 'last kept key');
  final exact = encodeHostEnvironment(nvHostToolkitFlutter, keys.sublist(0, nvHostEnvironmentMaxTables));
  c.eq(exact.length, capped.length, 'exactly MAX keys is not truncated');

  // Insets are copied as the OS reports them; the Rust runtime cleans and interprets them.
  final safe = ByteData.sublistView(encodeSafeAreaInsets(59, 1.5, 34, -2));
  c.eq(safe.lengthInBytes, nvWindowSafeAreaInsetsBytes, 'safe-area payload length');
  c.listEq([for (var i = 0; i < 4; i++) safe.getFloat32(i * 4, Endian.little)], [59.0, 1.5, 34.0, -2.0], 'edges');

  const hole = (x: 192.0, y: 10.0, width: 28.0, height: 28.0);
  final report = encodeDisplayCutoutReport(
    safeArea: (top: 42, right: 1, bottom: 2, left: 3),
    windowWidth: 412,
    windowHeight: 915,
    surface: (x: 4, y: 5, width: 400, height: 900),
    source: NvDisplayCutoutSource.rects,
    rects: List.filled(6, hole),
  );
  final rb = ByteData.sublistView(report);
  double f32(int at) => rb.getFloat32(at, Endian.little);
  c.eq(report.length, nvDisplayCutoutReportBytes, 'cutout report length');
  c.listEq([for (var i = 0; i < 10; i++) f32(i * 4)], [42.0, 1.0, 2.0, 3.0, 412.0, 915.0, 4.0, 5.0, 400.0, 900.0],
      'window and surface in record order');
  c.eq(report[NvDisplayCutoutReportLayout.source], NvDisplayCutoutSource.rects.code, 'source');
  c.eq(rb.getUint32(NvDisplayCutoutReportLayout.rectCount, Endian.little), nvDisplayCutoutMaxRects, 'at most four rects');
  const last = NvDisplayCutoutReportLayout.rects + 3 * NvDisplayCutoutRectLayout.size;
  c.listEq([for (var i = 0; i < 4; i++) f32(last + i * 4)], [192.0, 10.0, 28.0, 28.0], 'last rect');
  c.eq(report[last + NvDisplayCutoutRectLayout.kind], NvDisplayCutoutKind.none.code, 'the runtime classifies');

  // Display corner radii: generated constants, LE wire encoding, sanitization, and surface masking.
  c.eq(nvEventWindowDisplayCorners, 8, 'NV_EVENT_WINDOW_DISPLAY_CORNERS == 8');
  c.eq(nvWindowDisplayCornersBytes, 20, 'NV_WINDOW_DISPLAY_CORNERS_BYTES == 20');
  c.eq(NvDisplayCornerRadiiLayout.size, nvWindowDisplayCornersBytes, 'layout size matches constant');

  const iphone = NvDisplayCornerRadiiData.uniform(55.0, continuous: true);
  final iphoneBytes = iphone.encodeLeBytes();
  c.eq(iphoneBytes.length, nvWindowDisplayCornersBytes, 'display corners payload length');
  c.eq(NvDisplayCornerRadiiData.tryFromLeBytes(iphoneBytes), iphone, 'round-trips uniform continuous');
  c.that(!iphone.isZero, 'iphone corners non-zero');
  c.that(NvDisplayCornerRadiiData.zero.isZero, 'zero isZero');

  final asym = encodeDisplayCorners(12.5, 24.0, 36.25, 48.0, continuous: false);
  final ab = ByteData.sublistView(asym);
  c.eq(ab.getFloat32(NvDisplayCornerRadiiLayout.topLeft, Endian.little), 12.5, 'asym tl');
  c.eq(ab.getFloat32(NvDisplayCornerRadiiLayout.topRight, Endian.little), 24.0, 'asym tr');
  c.eq(ab.getFloat32(NvDisplayCornerRadiiLayout.bottomRight, Endian.little), 36.25, 'asym br');
  c.eq(ab.getFloat32(NvDisplayCornerRadiiLayout.bottomLeft, Endian.little), 48.0, 'asym bl');
  c.eq(ab.getUint32(NvDisplayCornerRadiiLayout.continuous, Endian.little), 0, 'asym continuous=0');

  final dirty = const NvDisplayCornerRadiiData(
    topLeft: double.nan,
    topRight: -8.0,
    bottomRight: double.infinity,
    bottomLeft: -0.0,
    continuous: true,
  ).encodeLeBytes();
  final db = ByteData.sublistView(dirty);
  for (var i = 0; i < 4; i++) {
    c.eq(db.getUint32(i * 4, Endian.little), 0, 'dirty corner $i sanitized to +0.0f bits');
  }
  c.eq(db.getUint32(NvDisplayCornerRadiiLayout.continuous, Endian.little), 1, 'dirty continuous preserved');

  // Strict wire rejection: wrong length or continuous > 1.
  c.eq(NvDisplayCornerRadiiData.tryFromLeBytes(Uint8List(19)), null, 'short payload rejected');
  c.eq(NvDisplayCornerRadiiData.tryFromLeBytes(Uint8List(21)), null, 'long payload rejected');
  final badCont = Uint8List.fromList(iphoneBytes);
  ByteData.sublistView(badCont).setUint32(NvDisplayCornerRadiiLayout.continuous, 2, Endian.little);
  c.eq(NvDisplayCornerRadiiData.tryFromLeBytes(badCont), null, 'continuous=2 rejected');

  // Surface masking in window coordinates (1.0pt tolerance).
  const full = NvDisplayCornerRadiiData(
    topLeft: 44,
    topRight: 42,
    bottomRight: 36,
    bottomLeft: 34,
    continuous: true,
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 400, windowHeight: 800, surface: (x: 0, y: 0, width: 400, height: 800)),
    full,
    'full-screen surface keeps all corners',
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 400, windowHeight: 800, surface: (x: 0.5, y: 1.0, width: 399, height: 798.5)),
    full,
    'within 1.0pt tolerance keeps all corners',
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 400, windowHeight: 800, surface: (x: 0, y: 0, width: 400, height: 400)),
    const NvDisplayCornerRadiiData(topLeft: 44, topRight: 42, bottomRight: 0, bottomLeft: 0, continuous: true),
    'top-half split keeps tl/tr',
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 400, windowHeight: 800, surface: (x: 0, y: 400, width: 400, height: 400)),
    const NvDisplayCornerRadiiData(topLeft: 0, topRight: 0, bottomRight: 36, bottomLeft: 34, continuous: true),
    'bottom-half split keeps br/bl',
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 400, windowHeight: 800, surface: (x: 20, y: 80, width: 360, height: 640)),
    NvDisplayCornerRadiiData.zero,
    'inset card masks to zero',
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 400, windowHeight: 800, surface: (x: 0, y: -50, width: 400, height: 800)),
    NvDisplayCornerRadiiData.zero,
    'scrolled off top masks to zero',
  );
  c.eq(
    full.forSurfaceInWindow(windowWidth: 0, windowHeight: 800, surface: (x: 0, y: 0, width: 400, height: 800)),
    NvDisplayCornerRadiiData.zero,
    'degenerate window masks to zero',
  );
  c.eq(iphone.hashCode, const NvDisplayCornerRadiiData.uniform(55.0, continuous: true).hashCode, 'equal hashCode');

  // Single-sourced Apple & desktop display-corner policy lookups (NvDisplayCornersPolicy).
  c.eq(
    inferAppleDisplayCorners(screenWidth: 402, screenHeight: 874, notchInset: 62),
    const NvDisplayCornerRadiiData.uniform(62.0, continuous: true),
    'iPhone 16/17 Pro portrait -> 62pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 956, screenHeight: 440, notchInset: 62),
    const NvDisplayCornerRadiiData.uniform(62.0, continuous: true),
    'iPhone 16/17 Pro Max landscape -> 62pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 420, screenHeight: 912, notchInset: 62),
    const NvDisplayCornerRadiiData.uniform(62.0, continuous: true),
    'iPhone Air -> 62pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 393, screenHeight: 852, notchInset: 59),
    const NvDisplayCornerRadiiData.uniform(55.0, continuous: true),
    'iPhone 15 Pro -> 55pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 390, screenHeight: 844, notchInset: 47),
    const NvDisplayCornerRadiiData.uniform(47.33, continuous: true),
    'iPhone 14 -> 47.33pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 428, screenHeight: 926, notchInset: 47),
    const NvDisplayCornerRadiiData.uniform(53.33, continuous: true),
    'iPhone 14 Plus -> 53.33pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 375, screenHeight: 812, notchInset: 50),
    const NvDisplayCornerRadiiData.uniform(44.0, continuous: true),
    'iPhone 12/13 mini portrait (notchInset=50) -> 44pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 812, screenHeight: 375, notchInset: 50),
    const NvDisplayCornerRadiiData.uniform(44.0, continuous: true),
    'iPhone 12/13 mini landscape (notchInset=50) -> 44pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 375, screenHeight: 812, notchInset: 44),
    const NvDisplayCornerRadiiData.uniform(39.0, continuous: true),
    'iPhone X/XS/11 Pro (notchInset=44) -> 39pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 414, screenHeight: 896, devicePixelRatio: 2.0),
    const NvDisplayCornerRadiiData.uniform(41.5, continuous: true),
    'iPhone XR/11 @2x -> 41.5pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 414, screenHeight: 896, devicePixelRatio: 3.0),
    const NvDisplayCornerRadiiData.uniform(39.0, continuous: true),
    'iPhone XS Max/11 Pro Max @3x -> 39pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 375, screenHeight: 667, notchInset: 20),
    NvDisplayCornerRadiiData.zero,
    'iPhone SE home-button -> zero',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 466, screenHeight: 678),
    const NvDisplayCornerRadiiData(topLeft: 8, topRight: 56, bottomRight: 56, bottomLeft: 8, continuous: true),
    'iPhone Duo cover portrait',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 678, screenHeight: 466, landscapePrimary: false),
    const NvDisplayCornerRadiiData(topLeft: 56, topRight: 56, bottomRight: 8, bottomLeft: 8, continuous: true),
    'iPhone Duo cover landscape secondary',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 678, screenHeight: 466, landscapePrimary: true),
    const NvDisplayCornerRadiiData(topLeft: 8, topRight: 8, bottomRight: 56, bottomLeft: 56, continuous: true),
    'iPhone Duo cover landscape primary',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 669, screenHeight: 951),
    const NvDisplayCornerRadiiData.uniform(50.0, continuous: true),
    'iPhone Duo inner -> 50pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 834, screenHeight: 1194, isPad: true),
    const NvDisplayCornerRadiiData.uniform(18.0, continuous: true),
    'iPad Pro 11" -> 18pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 768, screenHeight: 1024, isPad: true),
    NvDisplayCornerRadiiData.zero,
    'classic home-button iPad -> zero',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 205, screenHeight: 251, isWatch: true),
    const NvDisplayCornerRadiiData.uniform(46.0, continuous: true),
    'Apple Watch Ultra 49mm -> 46pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 208, screenHeight: 248, isWatch: true),
    const NvDisplayCornerRadiiData.uniform(49.0, continuous: true),
    'Apple Watch Series 10 46mm -> 49pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 162, screenHeight: 197, isWatch: true),
    const NvDisplayCornerRadiiData.uniform(34.0, continuous: true),
    'Apple Watch 40mm -> 34pt',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: 156, screenHeight: 195, isWatch: true),
    NvDisplayCornerRadiiData.zero,
    'Apple Watch Series 1-3 42mm -> zero',
  );
  c.eq(
    inferAppleDisplayCorners(screenWidth: double.nan, screenHeight: 852),
    NvDisplayCornerRadiiData.zero,
    'non-finite screen -> zero',
  );
  c.eq(
    macosWindowDisplayCorners(tahoeOrNewer: true),
    const NvDisplayCornerRadiiData.uniform(16.0, continuous: true),
    'macOS Tahoe window -> 16pt continuous',
  );
  c.eq(
    macosWindowDisplayCorners(tahoeOrNewer: false),
    const NvDisplayCornerRadiiData.uniform(10.0, continuous: true),
    'macOS legacy window -> 10pt continuous',
  );
  c.eq(
    macosWindowDisplayCorners(tahoeOrNewer: true, fullSizeContent: false),
    const NvDisplayCornerRadiiData(topLeft: 0, topRight: 0, bottomRight: 16, bottomLeft: 16, continuous: true),
    'macOS Tahoe with titlebar masks top corners',
  );
  c.eq(
    windows11DisplayCorners(),
    const NvDisplayCornerRadiiData.uniform(8.0, continuous: false),
    'Win11 standard window -> 8dp circular',
  );
  c.eq(
    windows11DisplayCorners(small: true),
    const NvDisplayCornerRadiiData.uniform(4.0, continuous: false),
    'Win11 small window -> 4dp circular',
  );
}
