import 'package:nativeview_adaptive_paint_dart/nativeview_adaptive_paint_dart.dart';
import 'package:test/test.dart';

void main() {
  group('AdaptivePaintTable generated metadata', () {
    test('exposes 4-word sparse nv.adaptive_paint schema and all value sets', () {
      expect(NvAdaptivePaintTables.all, hasLength(1));
      final info = NvAdaptivePaintTables.all.single;
      expect(info.name, 'nv.adaptive_paint');
      expect(AdaptivePaintTable.words, 4);
      expect(AdaptivePaintTable.dense, isFalse);
      expect(AdaptivePaintTable.defaults, hasLength(4));
      expect(NvSystemColor.none, 0);
      expect(NvSystemColor.info, 16);
      expect(NvSemanticTone.defaultValue, 0);
      expect(NvSemanticTone.attention, 5);
    });
  });

  group('AdaptivePaintChannel 3-tier precedence', () {
    test('prefers OS system resolver > dark pair > light fallback', () {
      const channel = AdaptivePaintChannel(
        systemRole: NvSystemColor.surfaceBase,
        tone: NvSemanticTone.emphasis,
        lightRgba: 0xFFFFFFFF,
        darkRgba: 0x18181BFF,
      );

      // Tier 1: OS system color wins when resolver returns a color.
      expect(
        channel.resolve(
          isDark: true,
          resolveSystem: (role, isDark) =>
              role == NvSystemColor.surfaceBase && isDark ? 0x111114FF : null,
        ),
        0x111114FF,
      );

      // Tier 2: Custom dark pair wins in dark mode when no system color resolves.
      expect(channel.resolve(isDark: true), 0x18181BFF);

      // Tier 3: Light/fixed fallback in light mode.
      expect(channel.resolve(isDark: false), 0xFFFFFFFF);
    });

    test('fixed RGBA channel ignores dark mode when darkRgba is null and systemRole is none', () {
      const fixed = AdaptivePaintChannel(
        systemRole: NvSystemColor.none,
        tone: NvSemanticTone.defaultValue,
        lightRgba: 0x38BDF8FF,
      );
      expect(fixed.resolve(isDark: false), 0x38BDF8FF);
      expect(fixed.resolve(isDark: true), 0x38BDF8FF);
    });
  });
}
