import 'package:nativeview_color_picker_dart/nativeview_color_picker_dart.dart';

final class ColorPickerCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void eq<T>(T actual, T expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }

  void ok(bool cond, String label) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected true');
    }
  }
}

void runColorPickerSuite(ColorPickerCheck c) {
  // Generated table + policy sanity.
  c.eq(ColorPickerTable.eventChange, 0, 'ColorPickerTable.eventChange');
  c.eq(ColorPickerTable.eventCommit, 1, 'ColorPickerTable.eventCommit');
  c.ok(nvColorPickerDefaultWidth == 44.0, 'defaultWidth');
  c.ok(nvColorPickerDefaultHeight == 32.0, 'defaultHeight');
  c.ok(nvColorPickerCornerRadius == 6.0, 'cornerRadius');
  c.ok(nvColorPickerBorderWidth == 1.0, 'borderWidth');
  c.ok(nvColorPickerCheckerSize == 4.0, 'checkerSize');
  c.eq(nvColorPickerDisabledOpacity, 0.5, 'disabledOpacity');
  c.eq(nvColorPickerSurfaceRgba(), NvColorPickerPolicy.colorPickerSurfaceRgba[0], 'lightSurface');
  c.eq(nvColorPickerSurfaceRgba(dark: true), NvColorPickerPolicy.colorPickerSurfaceRgba[1], 'darkSurface');
  c.eq(nvColorPickerBorderRgba(dark: true), NvColorPickerPolicy.colorPickerBorderRgba[1], 'darkBorder');
  c.eq(nvColorPickerTextRgba(dark: true), NvColorPickerPolicy.colorPickerTextRgba[1], 'darkText');
  c.eq(nvColorPickerCheckerLightRgba(), NvColorPickerPolicy.colorPickerCheckerLightRgba[0], 'checkerLight');
  c.eq(nvColorPickerCheckerDarkRgba(dark: true), NvColorPickerPolicy.colorPickerCheckerDarkRgba[1], 'checkerDark');

  // RGBA pack/unpack and alpha normalization.
  final sample = packColorRgba(0x0A, 0xBC, 0xEF, 0x80);
  c.eq(colorRed(sample), 0x0A, 'red');
  c.eq(colorGreen(sample), 0xBC, 'green');
  c.eq(colorBlue(sample), 0xEF, 'blue');
  c.eq(colorAlpha(sample), 0x80, 'alpha');

  final opaque = packColorRgba(0x0A, 0xBC, 0xEF);
  c.eq(normalizeColorAlpha(sample, supportsAlpha: false), opaque, 'clamp alpha when !supportsAlpha');
  c.eq(normalizeColorAlpha(sample, supportsAlpha: true), sample, 'preserve alpha when supportsAlpha');
  c.eq(decodeColorPayload(encodeColorPayload(sample, supportsAlpha: false)), opaque, 'payload !alpha');
  c.eq(decodeColorPayload(encodeColorPayload(sample, supportsAlpha: true)), sample, 'payload alpha');

  // Hex formatting & parsing.
  c.eq(formatHexRgb(sample), '#0abcef', 'formatHexRgb');
  c.eq(formatHexRgba(sample), '#0abcef80', 'formatHexRgba');
  c.eq(formatPickerHex(sample, supportsAlpha: false), '#0abcef', 'formatPickerHex opaque');
  c.eq(formatPickerHex(sample, supportsAlpha: true), '#0abcef80', 'formatPickerHex translucent');
  c.eq(formatPickerHex(opaque, supportsAlpha: true), '#0abcef', 'formatPickerHex full alpha omits aa');

  c.eq(parseHexColor('#0abcef'), opaque, 'parse #rrggbb');
  c.eq(parseHexColor(' #0ABCEF80 '), sample, 'parse #rrggbbaa trimmed uppercase');
  c.eq(parseHexColor('#f0a'), packColorRgba(0xFF, 0x00, 0xAA), 'parse #rgb');
  c.eq(parseHexColor('#f0a8'), packColorRgba(0xFF, 0x00, 0xAA, 0x88), 'parse #rgba');
  c.eq(parseHexColor('0abcef'), null, 'reject missing #');
  c.eq(parseHexColor('#12345'), null, 'reject 5 hex');
  c.eq(parseHexColor('#gggggg'), null, 'reject non-hex');
  c.eq(parseHexColor(''), null, 'reject empty');

  // Style resolution.
  final light = resolveColorPickerStyle();
  c.eq(light.surfaceRgba, nvColorPickerSurfaceRgba(), 'light surface');
  c.eq(light.radius, nvColorPickerCornerRadius, 'default radius');
  c.eq(light.opacity, 1.0, 'default opacity');
  final dark = resolveColorPickerStyle(dark: true, disabled: true, explicitZeroRadius: true);
  c.eq(dark.surfaceRgba, nvColorPickerSurfaceRgba(dark: true), 'dark surface');
  c.eq(dark.borderRgba, nvColorPickerBorderRgba(dark: true), 'dark border');
  c.eq(dark.radius, 0.0, 'explicit zero radius');
  c.eq(dark.opacity, nvColorPickerDisabledOpacity, 'disabled opacity');
  final tinted = resolveColorPickerStyle(tintRgba: 0xFFEB6325, disabled: true, explicitOpacity: 0.4);
  c.eq(tinted.borderRgba, 0xFFEB6325, 'tint overrides border');
  c.eq(tinted.opacity, 0.4, 'explicit opacity overrides disabled');
  c.ok(nvColorPickerPresetSwatches.length >= 10, 'preset swatches present');
}
