/// Packed little-endian RGBA8888 (`r | g << 8 | b << 16 | a << 24`) color codec,
/// alpha normalization, and CSS hex formatting/parsing matching `nativeview-color-picker`
/// Rust semantics across VM and Web.
library;

/// Curated preset color swatches (packed engine RGBA8888) shared by color picker dialogs.
const List<int> nvColorPickerPresetSwatches = <int>[
  0xFF2626DC, // #dc2626 red
  0xFF1673F9, // #f97316 orange
  0xFF08B3EA, // #eab308 yellow
  0xFF4AA316, // #16a34a green
  0xFF81B910, // #10b981 emerald
  0xFFE9A50E, // #0ea5e9 sky
  0xFFEB6325, // #2563eb blue
  0xFFE5464F, // #4f46e5 indigo
  0xFFED3A7C, // #7c3aed violet
  0xFF9948EC, // #ec4899 pink
  0xFF2A170F, // #0f172a slate-900
  0xFFFFFFFF, // #ffffff white
];

/// Packs 8-bit `(r, g, b, [a])` channels into a canonical little-endian RGBA8888 `u32` word.
int packColorRgba(int r, int g, int b, [int a = 0xFF]) =>
    ((r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24)) & 0xFFFFFFFF;

/// Extracts the red channel (`0..255`) from a packed RGBA8888 word.
int colorRed(int rgba) => rgba & 0xFF;

/// Extracts the green channel (`0..255`) from a packed RGBA8888 word.
int colorGreen(int rgba) => (rgba >>> 8) & 0xFF;

/// Extracts the blue channel (`0..255`) from a packed RGBA8888 word.
int colorBlue(int rgba) => (rgba >>> 16) & 0xFF;

/// Extracts the alpha channel (`0..255`) from a packed RGBA8888 word.
int colorAlpha(int rgba) => (rgba >>> 24) & 0xFF;

/// Enforces `supportsAlpha` semantics: preserves alpha when [supportsAlpha] is `true`,
/// otherwise forces alpha to `0xFF`.
int normalizeColorAlpha(int rgba, {required bool supportsAlpha}) {
  final u = rgba & 0xFFFFFFFF;
  return supportsAlpha ? u : ((u & 0x00FFFFFF) | 0xFF000000);
}

/// Encodes [rgba] into a `payload[0]` word (`u32` RGBA8888), clamping alpha to `0xFF`
/// when [supportsAlpha] is `false`.
int encodeColorPayload(int rgba, {required bool supportsAlpha}) =>
    normalizeColorAlpha(rgba, supportsAlpha: supportsAlpha);

/// Decodes a `payload[0]` word back into a canonical unsigned 32-bit RGBA8888 word.
int decodeColorPayload(int word) => word & 0xFFFFFFFF;

String _hexByte(int v) => (v & 0xFF).toRadixString(16).padLeft(2, '0');

/// Formats [rgba] as lowercase `#rrggbb`.
String formatHexRgb(int rgba) =>
    '#${_hexByte(colorRed(rgba))}${_hexByte(colorGreen(rgba))}${_hexByte(colorBlue(rgba))}';

/// Formats [rgba] as lowercase `#rrggbbaa`.
String formatHexRgba(int rgba) =>
    '${formatHexRgb(rgba)}${_hexByte(colorAlpha(rgba))}';

/// Formats [rgba] as `#rrggbbaa` when [supportsAlpha] is `true` and alpha < 255, else `#rrggbb`.
String formatPickerHex(int rgba, {required bool supportsAlpha}) {
  final norm = normalizeColorAlpha(rgba, supportsAlpha: supportsAlpha);
  return (supportsAlpha && colorAlpha(norm) < 0xFF) ? formatHexRgba(norm) : formatHexRgb(norm);
}

int? _parseHexNibble(int codeUnit) {
  if (codeUnit >= 0x30 && codeUnit <= 0x39) return codeUnit - 0x30;
  if (codeUnit >= 0x61 && codeUnit <= 0x66) return codeUnit - 0x61 + 10;
  if (codeUnit >= 0x41 && codeUnit <= 0x46) return codeUnit - 0x41 + 10;
  return null;
}

int? _parseHexByte(int hi, int lo) {
  final h = _parseHexNibble(hi);
  final l = _parseHexNibble(lo);
  if (h == null || l == null) return null;
  return (h << 4) | l;
}

/// Parses a CSS hex color string (`#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa`,
/// case-insensitive, optional surrounding whitespace) into a packed RGBA8888 word,
/// or `null` when malformed.
int? parseHexColor(String raw) {
  final s = raw.trim();
  if (s.isEmpty || s.codeUnitAt(0) != 0x23 /* '#' */) return null;
  final len = s.length - 1;
  switch (len) {
    case 3:
      final r = _parseHexNibble(s.codeUnitAt(1));
      final g = _parseHexNibble(s.codeUnitAt(2));
      final b = _parseHexNibble(s.codeUnitAt(3));
      if (r == null || g == null || b == null) return null;
      return packColorRgba(r * 17, g * 17, b * 17);
    case 4:
      final r = _parseHexNibble(s.codeUnitAt(1));
      final g = _parseHexNibble(s.codeUnitAt(2));
      final b = _parseHexNibble(s.codeUnitAt(3));
      final a = _parseHexNibble(s.codeUnitAt(4));
      if (r == null || g == null || b == null || a == null) return null;
      return packColorRgba(r * 17, g * 17, b * 17, a * 17);
    case 6:
      final r = _parseHexByte(s.codeUnitAt(1), s.codeUnitAt(2));
      final g = _parseHexByte(s.codeUnitAt(3), s.codeUnitAt(4));
      final b = _parseHexByte(s.codeUnitAt(5), s.codeUnitAt(6));
      if (r == null || g == null || b == null) return null;
      return packColorRgba(r, g, b);
    case 8:
      final r = _parseHexByte(s.codeUnitAt(1), s.codeUnitAt(2));
      final g = _parseHexByte(s.codeUnitAt(3), s.codeUnitAt(4));
      final b = _parseHexByte(s.codeUnitAt(5), s.codeUnitAt(6));
      final a = _parseHexByte(s.codeUnitAt(7), s.codeUnitAt(8));
      if (r == null || g == null || b == null || a == null) return null;
      return packColorRgba(r, g, b, a);
    default:
      return null;
  }
}
