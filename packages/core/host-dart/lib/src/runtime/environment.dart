/// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
/// which toolkit it renders with (`nvHostToolkit*`) and which node tables it realizes (the
/// `tableKey` of every registered module leaf). Controls with a native leaf choose it only when the
/// host declares that leaf's table; the runtime replays the latest report to every app it
/// attaches, so hosts send it after registering their leaves and again whenever the set changes.
/// Byte-identical to Rust `nativeview_abi::encode_host_environment` and the C++
/// `nv::host::encode_host_environment`.
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart';

/// The little-endian `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload for [toolkit] (`nvHostToolkit*`)
/// and [tableKeys], in order; keys past `nvHostEnvironmentMaxTables` are dropped.
Uint8List encodeHostEnvironment(int toolkit, List<Key64> tableKeys) {
  final count = tableKeys.length < nvHostEnvironmentMaxTables ? tableKeys.length : nvHostEnvironmentMaxTables;
  final out = Uint8List(nvHostEnvironmentHeaderBytes + count * 8);
  write32LE(out, 0, toolkit);
  write32LE(out, 4, count);
  for (var i = 0; i < count; i++) {
    tableKeys[i].writeLE(out, nvHostEnvironmentHeaderBytes + i * 8);
  }
  return out;
}

/// The `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload. The runtime cleans the values.
Uint8List encodeSafeAreaInsets(double top, double right, double bottom, double left) =>
    (ByteData(NvSafeAreaInsetsLayout.size)
          ..setFloat32(NvSafeAreaInsetsLayout.top, top, Endian.little)
          ..setFloat32(NvSafeAreaInsetsLayout.right, right, Endian.little)
          ..setFloat32(NvSafeAreaInsetsLayout.bottom, bottom, Endian.little)
          ..setFloat32(NvSafeAreaInsetsLayout.left, left, Endian.little))
        .buffer
        .asUint8List();

/// A rectangle in logical points.
typedef NvWindowRect = ({double x, double y, double width, double height});

/// The `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT` payload: what the OS says about the window and its
/// cutouts, in logical points. The runtime derives kind, shape and the part a [surface] sees.
Uint8List encodeDisplayCutoutReport({
  required ({double top, double right, double bottom, double left}) safeArea,
  required double windowWidth,
  required double windowHeight,
  required NvWindowRect surface,
  required NvDisplayCutoutSource source,
  Iterable<NvWindowRect> rects = const <NvWindowRect>[],
}) {
  final out = ByteData(NvDisplayCutoutReportLayout.size);
  void f32(int at, double v) => out.setFloat32(at, v, Endian.little);
  void rect(int at, NvWindowRect r) {
    f32(at, r.x);
    f32(at + 4, r.y);
    f32(at + 8, r.width);
    f32(at + 12, r.height);
  }

  f32(NvDisplayCutoutReportLayout.safeTop, safeArea.top);
  f32(NvDisplayCutoutReportLayout.safeRight, safeArea.right);
  f32(NvDisplayCutoutReportLayout.safeBottom, safeArea.bottom);
  f32(NvDisplayCutoutReportLayout.safeLeft, safeArea.left);
  f32(NvDisplayCutoutReportLayout.windowWidth, windowWidth);
  f32(NvDisplayCutoutReportLayout.windowHeight, windowHeight);
  rect(NvDisplayCutoutReportLayout.surfaceX, surface);
  out.setUint8(NvDisplayCutoutReportLayout.source, source.code);
  var count = 0;
  for (final r in rects.take(nvDisplayCutoutMaxRects)) {
    rect(NvDisplayCutoutReportLayout.rects + count * NvDisplayCutoutRectLayout.size, r);
    count++;
  }
  out.setUint32(NvDisplayCutoutReportLayout.rectCount, count, Endian.little);
  return out.buffer.asUint8List();
}
