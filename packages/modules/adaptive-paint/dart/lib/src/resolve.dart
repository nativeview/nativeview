/// Pure-Dart precedence helpers for `nv.adaptive_paint` channels.
library;

import 'nv_adaptive_paint_tables.generated.dart';

/// Callback resolving a non-zero [NvSystemColor] role for a host platform color scheme.
typedef SystemColorResolver = int? Function(int systemRole, bool isDark);

/// Resolved single-channel adaptive paint input extracted from `nv.adaptive_paint`.
final class AdaptivePaintChannel {
  const AdaptivePaintChannel({
    required this.systemRole,
    required this.tone,
    required this.lightRgba,
    this.darkRgba,
  });

  /// [NvSystemColor] role (`NvSystemColor.none` when unset).
  final int systemRole;

  /// [NvSemanticTone] hint (`NvSemanticTone.defaultValue` when unset).
  final int tone;

  /// Base (Light or fixed) RGBA color packed as `0xRRGGBBAA` or host color word.
  final int lightRgba;

  /// Optional Dark-mode RGBA color from `AdaptivePaintTable.dark*`.
  final int? darkRgba;

  /// Resolves the effective color honoring NativeView's 3-tier precedence:
  /// 1. OS [systemRole] when `!= NvSystemColor.none` and [resolveSystem] returns a color.
  /// 2. [darkRgba] when [isDark] is `true` and [darkRgba] is present.
  /// 3. Fallback [lightRgba].
  int resolve({
    required bool isDark,
    SystemColorResolver? resolveSystem,
  }) {
    if (systemRole != NvSystemColor.none && resolveSystem != null) {
      final osColor = resolveSystem(systemRole, isDark);
      if (osColor != null) {
        return osColor;
      }
    }
    if (isDark && darkRgba != null) {
      return darkRgba!;
    }
    return lightRgba;
  }
}
