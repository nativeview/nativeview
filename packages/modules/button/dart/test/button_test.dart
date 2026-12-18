import 'package:nativeview_button_dart/nativeview_button_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

int _packRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

void main() {
  group('ButtonTable & PressableTable generated mirrors', () {
    test('table keys and default rows match single-source schema', () {
      expect(ButtonTable.key, Key64.of('nv.button'));
      expect(PressableTable.key, Key64.of('nv.pressable'));
      expect(ButtonTable.words, 8);
      expect(PressableTable.words, 2);
      expect(ButtonTable.dense, isFalse);
      expect(PressableTable.dense, isFalse);
      expect(ButtonTable.defaults.length, ButtonTable.words);
      expect(PressableTable.defaults.length, PressableTable.words);
      // Default ButtonSize is Md (1) in word 3.
      expect(ButtonTable.defaults[ButtonTable.size.word], NvButtonSize.md);
    });

    test('policy arrays match variant and size counts', () {
      expect(NvButtonPolicy.buttonHeightPx, const <int>[30, 38, 46]);
      expect(NvButtonPolicy.buttonHpadPx, const <int>[10, 16, 20]);
      expect(NvButtonPolicy.buttonVpadPx, const <int>[6, 8, 12]);
      expect(NvButtonPolicy.buttonFontSizePx, const <int>[13, 14, 16]);
      expect(NvButtonPolicy.buttonRadiusPx, 8);
      expect(NvButtonPolicy.buttonBorderPx, 1);
      expect(NvButtonPolicy.buttonVariantFillRgba.length, 6);
      expect(NvButtonPolicy.buttonVariantFgRgba.length, 6);
      expect(NvButtonPolicy.buttonVariantBorderRgba.length, 6);
    });
  });

  group('resolveButtonStyle', () {
    test('resolves all 5 variants and 3 sizes from NvButtonPolicy', () {
      for (final v in <int>[
        NvButtonVariant.primary,
        NvButtonVariant.secondary,
        NvButtonVariant.ghost,
        NvButtonVariant.destructive,
        NvButtonVariant.outline,
        NvButtonVariant.glass,
      ]) {
        final st = resolveButtonStyle(variant: v, size: NvButtonSize.md);
        expect(st.fillRgba, NvButtonPolicy.buttonVariantFillRgba[v]);
        expect(st.fgRgba, NvButtonPolicy.buttonVariantFgRgba[v]);
        expect(st.borderRgba, NvButtonPolicy.buttonVariantBorderRgba[v]);
        final expectBorder = ((NvButtonPolicy.buttonVariantBorderRgba[v] >>> 24) & 0xFF) > 0;
        expect(st.borderWidth, expectBorder ? NvButtonPolicy.buttonBorderPx.toDouble() : 0.0);
        expect(st.radius, NvButtonPolicy.buttonRadiusPx.toDouble());
        expect(st.fontWeight, nvButtonDefaultFontWeight);
        expect(st.opacity, 1.0);
        expect(st.effectiveDisabled, isFalse);
      }

      for (final s in <int>[NvButtonSize.sm, NvButtonSize.md, NvButtonSize.lg]) {
        final st = resolveButtonStyle(size: s);
        expect(st.minHeight, NvButtonPolicy.buttonHeightPx[s].toDouble());
        expect(st.padX, NvButtonPolicy.buttonHpadPx[s].toDouble());
        expect(st.padY, NvButtonPolicy.buttonVpadPx[s].toDouble());
        expect(st.fontSize, NvButtonPolicy.buttonFontSizePx[s].toDouble());
      }
    });

    test('dark resolves every variant from the generated dark palette', () {
      for (var v = 0; v < NvButtonPolicy.buttonVariantFillDarkRgba.length; v++) {
        final st = resolveButtonStyle(variant: v, dark: true);
        expect(st.fillRgba, NvButtonPolicy.buttonVariantFillDarkRgba[v]);
        expect(st.fgRgba, NvButtonPolicy.buttonVariantFgDarkRgba[v]);
        expect(st.borderRgba, NvButtonPolicy.buttonVariantBorderDarkRgba[v]);
      }
      expect(
        resolveButtonStyle(variant: NvButtonVariant.secondary, dark: true).fillRgba,
        isNot(resolveButtonStyle(variant: NvButtonVariant.secondary).fillRgba),
      );
    });

    test('applies tint per variant semantics and Visual/Typography overrides win', () {
      final tint = _packRgba(16, 185, 129);
      final primaryTint = resolveButtonStyle(variant: NvButtonVariant.primary, tintRgba: tint);
      expect(primaryTint.fillRgba, tint);

      final outlineTint = resolveButtonStyle(variant: NvButtonVariant.outline, tintRgba: tint);
      expect(outlineTint.fgRgba, tint);
      expect(outlineTint.borderRgba, tint);
      expect(outlineTint.borderWidth, NvButtonPolicy.buttonBorderPx.toDouble());

      final ghostTint = resolveButtonStyle(variant: NvButtonVariant.ghost, tintRgba: tint);
      expect(ghostTint.fgRgba, tint);
      expect(ghostTint.fillRgba, 0);

      final customBg = _packRgba(124, 58, 237);
      final customBorder = _packRgba(234, 179, 8);
      final customFg = _packRgba(254, 240, 138);
      final overridden = resolveButtonStyle(
        variant: NvButtonVariant.primary,
        tintRgba: tint,
        visBackgroundRgba: customBg,
        visBorderColorRgba: customBorder,
        visBorderWidth: 2.5,
        visBorderRadius: 18.0,
        explicitOpacity: 0.75,
        explicitColorRgba: customFg,
        explicitFontSize: 20.0,
        explicitFontWeight: 700,
      );
      expect(overridden.fillRgba, customBg);
      expect(overridden.borderRgba, customBorder);
      expect(overridden.borderWidth, 2.5);
      expect(overridden.radius, 18.0);
      expect(overridden.opacity, 0.75);
      expect(overridden.fgRgba, customFg);
      expect(overridden.fontSize, 20.0);
      expect(overridden.fontWeight, 700);
    });

    test('disabled, loading, and coreDisabled modulate opacity and clamp invalid inputs', () {
      final loading = resolveButtonStyle(loading: true);
      expect(loading.effectiveDisabled, isTrue);
      expect(loading.opacity, nvButtonDisabledOpacity);

      final coreBlocked = resolveButtonStyle(coreDisabled: true, explicitOpacity: 0.3);
      expect(coreBlocked.effectiveDisabled, isTrue);
      expect(coreBlocked.opacity, 0.3);

      final corrupt = resolveButtonStyle(
        variant: 99,
        size: -1,
        visBorderWidth: double.nan,
        visBorderRadius: double.infinity,
        explicitOpacity: double.nan,
        explicitFontSize: -5.0,
        explicitFontWeight: 0,
      );
      expect(corrupt.variant, NvButtonVariant.primary);
      expect(corrupt.size, NvButtonSize.md);
      expect(corrupt.radius, NvButtonPolicy.buttonRadiusPx.toDouble());
      expect(corrupt.fontSize, NvButtonPolicy.buttonFontSizePx[NvButtonSize.md].toDouble());
      expect(corrupt.fontWeight, nvButtonDefaultFontWeight);
      expect(corrupt.opacity, 1.0);
    });

    test('Rgba.scaleAlpha scales only the packed alpha channel', () {
      final red = _packRgba(255, 0, 0, 200);
      final half = Rgba(red).scaleAlpha(0.5).packed;
      expect(half & 0x00FFFFFF, red & 0x00FFFFFF);
      expect((half >>> 24) & 0xFF, 100);
      expect(Rgba(red).scaleAlpha(2.0).packed, red, reason: 'factor clamps to 1');
      expect(Rgba(red).scaleAlpha(-1.0).a, 0, reason: 'factor clamps to 0');
      expect(Rgba(red).scaleAlpha(double.nan).packed, red, reason: 'non-finite keeps alpha');
    });
  });
}
