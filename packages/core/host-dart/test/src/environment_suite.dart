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

  // Display cutout classification & little-endian wire encoding.
  final (islandKind, islandEdge, islandRadius) = classifyDisplayCutoutRect(133.5, 11, 126, 37, 393, 852);
  c.eq(islandKind, NvDisplayCutoutKind.dynamicIsland, 'iPhone pill classified as dynamicIsland');
  c.eq(islandEdge, NvDisplayCutoutEdge.top, 'iPhone pill on top edge');
  c.that((islandRadius - 18.5).abs() < 0.01, 'iPhone pill corner radius');

  final (holeKind, holeEdge, _) = classifyDisplayCutoutRect(184, 8, 24, 24, 392, 852);
  c.eq(holeKind, NvDisplayCutoutKind.punchHole, '24x24 cutout classified as punchHole');
  c.eq(holeEdge, NvDisplayCutoutEdge.top, 'punchHole on top edge');

  final (notchKind, notchEdge, _) = classifyDisplayCutoutRect(110, 0, 170, 32, 390, 844);
  c.eq(notchKind, NvDisplayCutoutKind.notch, 'edge-attached cutout classified as notch');
  c.eq(notchEdge, NvDisplayCutoutEdge.top, 'notch on top edge');

  final cutoutBytes = encodeDisplayCutout(
    safeTop: 59,
    rects: <NvDisplayCutoutRectData>[
      const NvDisplayCutoutRectData(
        x: 133.5,
        y: 11,
        width: 126,
        height: 37,
        cornerRadius: 18.5,
        kind: NvDisplayCutoutKind.dynamicIsland,
        edge: NvDisplayCutoutEdge.top,
      ),
    ],
  );
  c.eq(cutoutBytes.length, nvDisplayCutoutHeaderBytes + nvDisplayCutoutRectBytes, '1-rect cutout payload length');
  c.eq(cutoutBytes[16], NvDisplayCutoutKind.dynamicIsland.code, 'cutout header kind');
  c.eq(cutoutBytes[17], 1, 'cutout header rect count');
}
