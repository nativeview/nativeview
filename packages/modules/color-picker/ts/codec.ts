/** Packs 8-bit `(r, g, b, a)` channels into a canonical little-endian RGBA8888 `u32` word. */
export function packColorRgba(r: number, g: number, b: number, a = 0xff): number {
  return (((r & 0xff) | ((g & 0xff) << 8) | ((b & 0xff) << 16) | ((a & 0xff) << 24)) >>> 0);
}

/** Extracts red (`0..255`) from a packed RGBA8888 word. */
export function colorRed(rgba: number): number {
  return rgba & 0xff;
}

/** Extracts green (`0..255`) from a packed RGBA8888 word. */
export function colorGreen(rgba: number): number {
  return (rgba >>> 8) & 0xff;
}

/** Extracts blue (`0..255`) from a packed RGBA8888 word. */
export function colorBlue(rgba: number): number {
  return (rgba >>> 16) & 0xff;
}

/** Extracts alpha (`0..255`) from a packed RGBA8888 word. */
export function colorAlpha(rgba: number): number {
  return (rgba >>> 24) & 0xff;
}

/** Enforces `supportsAlpha`: preserves alpha when `true`, forces `0xFF` otherwise. */
export function normalizeColorAlpha(rgba: number, supportsAlpha: boolean): number {
  const u = rgba >>> 0;
  return supportsAlpha ? u : (((u & 0x00ff_ffff) | 0xff00_0000) >>> 0);
}

/** Encodes a packed RGBA8888 color for `payload[0]`, clamping alpha when `!supportsAlpha`. */
export function encodeColorPayload(rgba: number, supportsAlpha: boolean): number {
  return normalizeColorAlpha(rgba, supportsAlpha);
}

/** Decodes a `payload[0]` word back into an unsigned 32-bit RGBA8888 word. */
export function decodeColorPayload(word: number): number {
  return word >>> 0;
}

function hexByte(v: number): string {
  return (v & 0xff).toString(16).padStart(2, '0');
}

/** Formats `rgba` as lowercase `#rrggbb`. */
export function formatHexRgb(rgba: number): string {
  return `#${hexByte(colorRed(rgba))}${hexByte(colorGreen(rgba))}${hexByte(colorBlue(rgba))}`;
}

/** Formats `rgba` as lowercase `#rrggbbaa`. */
export function formatHexRgba(rgba: number): string {
  return `${formatHexRgb(rgba)}${hexByte(colorAlpha(rgba))}`;
}

/** Formats `rgba` as `#rrggbbaa` when `supportsAlpha` is true and alpha < 255, else `#rrggbb`. */
export function formatPickerHex(rgba: number, supportsAlpha: boolean): string {
  const norm = normalizeColorAlpha(rgba, supportsAlpha);
  return supportsAlpha && colorAlpha(norm) < 0xff ? formatHexRgba(norm) : formatHexRgb(norm);
}

function parseNibble(code: number): number {
  if (code >= 0x30 && code <= 0x39) return code - 0x30;
  if (code >= 0x61 && code <= 0x66) return code - 0x61 + 10;
  if (code >= 0x41 && code <= 0x46) return code - 0x41 + 10;
  return -1;
}

function parseByte(hi: number, lo: number): number {
  const h = parseNibble(hi);
  const l = parseNibble(lo);
  return h < 0 || l < 0 ? -1 : (h << 4) | l;
}

/** Parses `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa` (case-insensitive) into packed RGBA8888. */
export function parseHexColor(raw: string): number | null {
  const s = raw.trim();
  if (s.length === 0 || s.charCodeAt(0) !== 0x23) return null;
  const len = s.length - 1;
  if (len === 3 || len === 4) {
    const r = parseNibble(s.charCodeAt(1));
    const g = parseNibble(s.charCodeAt(2));
    const b = parseNibble(s.charCodeAt(3));
    const a = len === 4 ? parseNibble(s.charCodeAt(4)) : 15;
    if ((r | g | b | a) < 0) return null;
    return packColorRgba(r * 17, g * 17, b * 17, a * 17);
  }
  if (len === 6 || len === 8) {
    const r = parseByte(s.charCodeAt(1), s.charCodeAt(2));
    const g = parseByte(s.charCodeAt(3), s.charCodeAt(4));
    const b = parseByte(s.charCodeAt(5), s.charCodeAt(6));
    const a = len === 8 ? parseByte(s.charCodeAt(7), s.charCodeAt(8)) : 0xff;
    if ((r | g | b | a) < 0) return null;
    return packColorRgba(r, g, b, a);
  }
  return null;
}
