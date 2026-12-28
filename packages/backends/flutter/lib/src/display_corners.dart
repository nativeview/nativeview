/// Hardware display corner radii resolution for Flutter hosts: optional native [MethodChannel]
/// query (for exact Android 12+ `WindowInsets.getRoundedCorner` or iOS `_displayCornerRadius`)
/// with accurate platform/device fallback from `(TargetPlatform, Size, devicePixelRatio, viewPadding)`.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter/services.dart' show MethodChannel, MissingPluginException, PlatformException;
import 'package:flutter/widgets.dart' show EdgeInsets, Size;
import 'package:nativeview_host/nativeview_host.dart';

/// Optional native plugin channel supplying exact window display corner radii in logical points/dp.
///
/// Method `getDisplayCorners` returns a map `{topLeft, topRight, bottomRight, bottomLeft, continuous}`.
const MethodChannel nvDisplayCornersChannel = MethodChannel('io.github.nativeview/window_display_corners');

/// Parses a `MethodChannel` `getDisplayCorners` reply into [NvDisplayCornerRadiiData], or `null`
/// if absent/malformed.
NvDisplayCornerRadiiData? parsePlatformDisplayCorners(Object? raw) {
  if (raw is! Map<Object?, Object?>) return null;
  double? numField(String k) {
    final v = raw[k];
    return v is num ? v.toDouble() : null;
  }

  final tl = numField('topLeft');
  final tr = numField('topRight');
  final br = numField('bottomRight');
  final bl = numField('bottomLeft');
  if (tl == null || tr == null || br == null || bl == null) return null;
  final cont = raw['continuous'];
  final continuous = cont is bool ? cont : (cont is num ? cont != 0 : false);
  return NvDisplayCornerRadiiData(
    topLeft: tl,
    topRight: tr,
    bottomRight: br,
    bottomLeft: bl,
    continuous: continuous,
  ).sanitized();
}

/// Queries [channel] for platform-exact display corner radii. Returns `unsupported: true` when no
/// native plugin is registered so callers avoid repeated steady-state probes.
Future<({NvDisplayCornerRadiiData? corners, bool unsupported})> queryPlatformDisplayCorners({
  MethodChannel channel = nvDisplayCornersChannel,
}) async {
  try {
    final raw = await channel.invokeMethod<Object?>('getDisplayCorners');
    return (corners: parsePlatformDisplayCorners(raw), unsupported: false);
  } on MissingPluginException {
    return (corners: null, unsupported: true);
  } on PlatformException {
    return (corners: null, unsupported: false);
  }
}

/// Infers hardware display corner radii from Flutter metrics when no explicit override or native
/// plugin value is supplied.
///
/// Pass [physicalScreenSize] (logical points from `FlutterView.display.size / devicePixelRatio`,
/// NOT a Split View pane `MediaQuery.size`) so narrow iPad Split View / Slide Over panes resolve
/// as iPads (`shortSide >= 700`) rather than misclassifying as iPhones.
///
/// Desktop platforms (`macOS`, `windows`, `linux`) return [NvDisplayCornerRadiiData.zero] when no
/// native plugin reports window chrome state, avoiding false rounding under titlebars or maximized
/// windows.
NvDisplayCornerRadiiData inferDisplayCornerRadii({
  required TargetPlatform platform,
  required Size logicalSize,
  required double devicePixelRatio,
  required EdgeInsets viewPadding,
  Size? physicalScreenSize,
}) {
  if (!logicalSize.isFinite || logicalSize.isEmpty) return NvDisplayCornerRadiiData.zero;
  switch (platform) {
    case TargetPlatform.iOS:
      final screen = (physicalScreenSize != null && physicalScreenSize.isFinite && !physicalScreenSize.isEmpty)
          ? physicalScreenSize
          : logicalSize;
      final shortSide = math.min(screen.width, screen.height);
      final isPad = shortSide >= NvDisplayCornersPolicy.platformWindowCornersX100[1].toDouble();
      final notchInset = math.max(viewPadding.top, math.max(viewPadding.left, viewPadding.right));
      return inferAppleDisplayCorners(
        screenWidth: screen.width,
        screenHeight: screen.height,
        notchInset: notchInset,
        isPad: isPad,
        devicePixelRatio: devicePixelRatio,
        bottomInset: viewPadding.bottom,
      );
    case TargetPlatform.macOS:
    case TargetPlatform.windows:
    case TargetPlatform.linux:
    case TargetPlatform.android:
    case TargetPlatform.fuchsia:
      return NvDisplayCornerRadiiData.zero;
  }
}
