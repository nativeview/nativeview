/// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
/// which toolkit it renders with (`nvHostToolkit*`) and which node tables it realizes (the
/// `tableKey` of every registered module leaf). Controls with a native leaf choose it only when the
/// host declares that leaf's table; the runtime replays the latest report to every app it
/// attaches, so hosts send it after registering their leaves and again whenever the set changes.
/// Byte-identical to Rust `nativeview_abi::encode_host_environment` and the C++
/// `nv::host::encode_host_environment`.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_display_corners_policy.generated.dart';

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

double _sanitizeCornerRadius(double v) => v.isFinite && v > 0.0 ? v : 0.0;

/// Physical display corner radii (in logical points/dp) and corner continuity
/// (`NV_EVENT_WINDOW_DISPLAY_CORNERS`, 20 bytes LE).
final class NvDisplayCornerRadiiData {
  const NvDisplayCornerRadiiData({
    required this.topLeft,
    required this.topRight,
    required this.bottomRight,
    required this.bottomLeft,
    this.continuous = false,
  });

  const NvDisplayCornerRadiiData.uniform(double radius, {bool continuous = false})
      : this(
          topLeft: radius,
          topRight: radius,
          bottomRight: radius,
          bottomLeft: radius,
          continuous: continuous,
        );

  /// All-zero square display corners (`continuous = false`).
  static const NvDisplayCornerRadiiData zero = NvDisplayCornerRadiiData(
    topLeft: 0,
    topRight: 0,
    bottomRight: 0,
    bottomLeft: 0,
  );

  /// Edge flushness tolerance in logical points when masking display corners for a surface.
  static const double edgeTolerance = 1.0;

  final double topLeft;
  final double topRight;
  final double bottomRight;
  final double bottomLeft;
  final bool continuous;

  /// `true` when all four sanitized corner radii are `0.0`.
  bool get isZero =>
      _sanitizeCornerRadius(topLeft) == 0.0 &&
      _sanitizeCornerRadius(topRight) == 0.0 &&
      _sanitizeCornerRadius(bottomRight) == 0.0 &&
      _sanitizeCornerRadius(bottomLeft) == 0.0;

  /// Returns a copy with any non-finite, negative, or `-0.0` radii clamped to `+0.0`.
  NvDisplayCornerRadiiData sanitized() => NvDisplayCornerRadiiData(
        topLeft: _sanitizeCornerRadius(topLeft),
        topRight: _sanitizeCornerRadius(topRight),
        bottomRight: _sanitizeCornerRadius(bottomRight),
        bottomLeft: _sanitizeCornerRadius(bottomLeft),
        continuous: continuous,
      );

  /// Masks display corners to only those where [surface] is flush (within [tolerance] logical
  /// points) with the corresponding edges of the `(windowWidth, windowHeight)` window.
  NvDisplayCornerRadiiData forSurfaceInWindow({
    required double windowWidth,
    required double windowHeight,
    required NvWindowRect surface,
    double tolerance = edgeTolerance,
  }) {
    if (!windowWidth.isFinite ||
        !windowHeight.isFinite ||
        !surface.x.isFinite ||
        !surface.y.isFinite ||
        !surface.width.isFinite ||
        !surface.height.isFinite ||
        windowWidth <= 0 ||
        windowHeight <= 0 ||
        surface.width <= 0 ||
        surface.height <= 0) {
      return zero;
    }
    final right = surface.x + surface.width;
    final bottom = surface.y + surface.height;
    if (!right.isFinite || !bottom.isFinite) return zero;
    final tol = tolerance.isFinite && tolerance >= 0 ? tolerance : edgeTolerance;
    final atLeft = surface.x.abs() <= tol;
    final atTop = surface.y.abs() <= tol;
    final atRight = (right - windowWidth).abs() <= tol;
    final atBottom = (bottom - windowHeight).abs() <= tol;
    final tl = (atTop && atLeft) ? _sanitizeCornerRadius(topLeft) : 0.0;
    final tr = (atTop && atRight) ? _sanitizeCornerRadius(topRight) : 0.0;
    final br = (atBottom && atRight) ? _sanitizeCornerRadius(bottomRight) : 0.0;
    final bl = (atBottom && atLeft) ? _sanitizeCornerRadius(bottomLeft) : 0.0;
    final anyCorner = tl > 0.0 || tr > 0.0 || br > 0.0 || bl > 0.0;
    return NvDisplayCornerRadiiData(
      topLeft: tl,
      topRight: tr,
      bottomRight: br,
      bottomLeft: bl,
      continuous: anyCorner && continuous,
    );
  }

  /// Encodes the sanitized radii into the canonical 20-byte little-endian
  /// `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload (`nvWindowDisplayCornersBytes`).
  Uint8List encodeLeBytes() {
    assert(NvDisplayCornerRadiiLayout.size == nvWindowDisplayCornersBytes);
    final out = ByteData(nvWindowDisplayCornersBytes)
      ..setFloat32(NvDisplayCornerRadiiLayout.topLeft, _sanitizeCornerRadius(topLeft), Endian.little)
      ..setFloat32(NvDisplayCornerRadiiLayout.topRight, _sanitizeCornerRadius(topRight), Endian.little)
      ..setFloat32(NvDisplayCornerRadiiLayout.bottomRight, _sanitizeCornerRadius(bottomRight), Endian.little)
      ..setFloat32(NvDisplayCornerRadiiLayout.bottomLeft, _sanitizeCornerRadius(bottomLeft), Endian.little)
      ..setUint32(NvDisplayCornerRadiiLayout.continuous, continuous ? 1 : 0, Endian.little);
    return out.buffer.asUint8List();
  }

  /// Strictly parses a 20-byte little-endian `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload, returning
  /// `null` on wrong length or `continuous > 1`.
  static NvDisplayCornerRadiiData? tryFromLeBytes(Uint8List bytes) {
    if (bytes.length != nvWindowDisplayCornersBytes) return null;
    final bd = ByteData.sublistView(bytes);
    final c = bd.getUint32(NvDisplayCornerRadiiLayout.continuous, Endian.little);
    if (c > 1) return null;
    return NvDisplayCornerRadiiData(
      topLeft: _sanitizeCornerRadius(bd.getFloat32(NvDisplayCornerRadiiLayout.topLeft, Endian.little)),
      topRight: _sanitizeCornerRadius(bd.getFloat32(NvDisplayCornerRadiiLayout.topRight, Endian.little)),
      bottomRight: _sanitizeCornerRadius(bd.getFloat32(NvDisplayCornerRadiiLayout.bottomRight, Endian.little)),
      bottomLeft: _sanitizeCornerRadius(bd.getFloat32(NvDisplayCornerRadiiLayout.bottomLeft, Endian.little)),
      continuous: c == 1,
    );
  }

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is NvDisplayCornerRadiiData &&
          topLeft == other.topLeft &&
          topRight == other.topRight &&
          bottomRight == other.bottomRight &&
          bottomLeft == other.bottomLeft &&
          continuous == other.continuous;

  @override
  int get hashCode => Object.hash(topLeft, topRight, bottomRight, bottomLeft, continuous);

  @override
  String toString() =>
      'NvDisplayCornerRadiiData(tl: $topLeft, tr: $topRight, br: $bottomRight, bl: $bottomLeft, continuous: $continuous)';
}

/// Encodes `NV_EVENT_WINDOW_DISPLAY_CORNERS` (`20` bytes LE) from per-corner radii and continuity.
Uint8List encodeDisplayCorners(
  double topLeft,
  double topRight,
  double bottomRight,
  double bottomLeft, {
  bool continuous = false,
}) =>
    NvDisplayCornerRadiiData(
      topLeft: topLeft,
      topRight: topRight,
      bottomRight: bottomRight,
      bottomLeft: bottomLeft,
      continuous: continuous,
    ).encodeLeBytes();

/// Infers physical hardware display corner radii for Apple devices (iPhone, iPad, Apple Watch)
/// from logical `(screenWidth, screenHeight)` using the generated [NvDisplayCornersPolicy] tables
/// (`[INV:host-policy-single-source]`).
///
/// Pass `max(vp.top, max(vp.left, vp.right))` as [notchInset] so landscape iPhone 12/13 mini
/// (`375x812@3`) reports `44pt` consistently with portrait; preserves landscape orientation for
/// the asymmetric iPhone Duo cover display (`466x678`).
NvDisplayCornerRadiiData inferAppleDisplayCorners({
  required double screenWidth,
  required double screenHeight,
  double notchInset = 0.0,
  bool isPad = false,
  bool isWatch = false,
  bool landscapePrimary = false,
  double devicePixelRatio = 0.0,
  double bottomInset = 0.0,
}) {
  if (!screenWidth.isFinite || !screenHeight.isFinite || screenWidth <= 0.0 || screenHeight <= 0.0) {
    return NvDisplayCornerRadiiData.zero;
  }
  final shortSide = math.min(screenWidth, screenHeight);
  final longSide = math.max(screenWidth, screenHeight);
  bool match(double sw, double lh) => (shortSide - sw).abs() <= 1.0 && (longSide - lh).abs() <= 1.0;

  if (isWatch) {
    final watchTable = NvDisplayCornersPolicy.appleWatchCornerTable;
    for (var i = 0; i + 2 < watchTable.length; i += 3) {
      if (match(watchTable[i] / 10.0, watchTable[i + 1] / 10.0)) {
        final r = watchTable[i + 2] / 100.0;
        return r > 0.0 ? NvDisplayCornerRadiiData.uniform(r, continuous: true) : NvDisplayCornerRadiiData.zero;
      }
    }
    return NvDisplayCornerRadiiData.zero;
  }

  final platform = NvDisplayCornersPolicy.platformWindowCornersX100;
  final ipadRadius = platform[0] / 100.0;
  final ipadMinShortPt = platform[1].toDouble();
  if (isPad || shortSide >= ipadMinShortPt) {
    final classicSquare = match(768.0, 1024.0) || match(810.0, 1080.0) || match(834.0, 1112.0);
    if (classicSquare || shortSide < ipadMinShortPt) return NvDisplayCornerRadiiData.zero;
    final hasInsetHint = (notchInset.isFinite && notchInset > 0.0) || (bottomInset.isFinite && bottomInset > 0.0);
    if (match(1024.0, 1366.0) && hasInsetHint && bottomInset < 15.0 && notchInset < 24.0) {
      return NvDisplayCornerRadiiData.zero;
    }
    return NvDisplayCornerRadiiData.uniform(ipadRadius, continuous: true);
  }

  final duo = NvDisplayCornersPolicy.iphoneDuoCoverSpec;
  if (match(duo[0].toDouble(), duo[1].toDouble())) {
    final hinge = duo[2] / 100.0;
    final outer = duo[3] / 100.0;
    if (screenWidth > screenHeight) {
      return landscapePrimary
          ? NvDisplayCornerRadiiData(
              topLeft: hinge,
              topRight: hinge,
              bottomRight: outer,
              bottomLeft: outer,
              continuous: true,
            )
          : NvDisplayCornerRadiiData(
              topLeft: outer,
              topRight: outer,
              bottomRight: hinge,
              bottomLeft: hinge,
              continuous: true,
            );
    }
    return NvDisplayCornerRadiiData(
      topLeft: hinge,
      topRight: outer,
      bottomRight: outer,
      bottomLeft: hinge,
      continuous: true,
    );
  }

  final mini = NvDisplayCornersPolicy.iphoneMiniSpec;
  if (match(mini[0].toDouble(), mini[1].toDouble()) && notchInset.isFinite && notchInset > mini[2].toDouble()) {
    final r = mini[3] / 100.0;
    return r > 0.0 ? NvDisplayCornerRadiiData.uniform(r, continuous: true) : NvDisplayCornerRadiiData.zero;
  }

  final table = NvDisplayCornersPolicy.iphoneCornerTable;
  for (var i = 0; i + 2 < table.length; i += 3) {
    if (!match(table[i].toDouble(), table[i + 1].toDouble())) continue;
    var rx100 = table[i + 2];
    // 414x896@3x (XS Max / 11 Pro Max) uses the X/11 Pro corner radius (375x812 entry).
    if (table[i] == 414 && table[i + 1] == 896 && devicePixelRatio.isFinite && devicePixelRatio >= 2.5) {
      for (var j = 0; j + 2 < table.length; j += 3) {
        if (table[j] == mini[0] && table[j + 1] == mini[1]) {
          rx100 = table[j + 2];
          break;
        }
      }
    }
    final r = rx100 / 100.0;
    return r > 0.0 ? NvDisplayCornerRadiiData.uniform(r, continuous: true) : NvDisplayCornerRadiiData.zero;
  }
  return NvDisplayCornerRadiiData.zero;
}

/// macOS floating window display corner radii from [NvDisplayCornersPolicy.platformWindowCornersX100].
NvDisplayCornerRadiiData macosWindowDisplayCorners({required bool tahoeOrNewer, bool fullSizeContent = true}) {
  final platform = NvDisplayCornersPolicy.platformWindowCornersX100;
  final r = (tahoeOrNewer ? platform[2] : platform[3]) / 100.0;
  return fullSizeContent
      ? NvDisplayCornerRadiiData.uniform(r, continuous: true)
      : NvDisplayCornerRadiiData(topLeft: 0.0, topRight: 0.0, bottomRight: r, bottomLeft: r, continuous: true);
}

/// Windows 11 DWM rounded window display corner radii from [NvDisplayCornersPolicy.platformWindowCornersX100].
NvDisplayCornerRadiiData windows11DisplayCorners({bool small = false}) {
  final platform = NvDisplayCornersPolicy.platformWindowCornersX100;
  final r = (small ? platform[5] : platform[4]) / 100.0;
  return NvDisplayCornerRadiiData.uniform(r, continuous: false);
}
