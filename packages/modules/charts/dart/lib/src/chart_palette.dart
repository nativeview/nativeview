/// Semantic color slots and resolved 14-slot packed-RGBA [NveChartPalette] (`nve.res.chart_palette`).
library;

import 'dart:typed_data';

const int chartColorSlotCount = 14;

enum NveChartColorSlot {
  series0,
  series1,
  series2,
  series3,
  series4,
  series5,
  bg,
  surface,
  grid,
  axis,
  text,
  textMuted,
  focus,
  threshold;

  static NveChartColorSlot fromWire(int raw) =>
      raw >= 0 && raw < values.length ? values[raw] : NveChartColorSlot.series0;

  static NveChartColorSlot series(int index) => values[index % 6];
}

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Resolved 14-slot packed-RGBA chart palette (`nve.res.chart_palette`, 56 bytes).
final class NveChartPalette {
  const NveChartPalette({
    required this.bg,
    required this.surface,
    required this.grid,
    required this.axis,
    required this.text,
    required this.textMuted,
    required this.focus,
    required this.threshold,
    required this.series,
  });

  static const int wordCount = 14;
  static const int byteCount = wordCount * 4;

  final int bg;
  final int surface;
  final int grid;
  final int axis;
  final int text;
  final int textMuted;
  final int focus;
  final int threshold;
  final List<int> series;

  static final NveChartPalette defaultDark = NveChartPalette(
    bg: _rgba(0x09, 0x09, 0x0B),
    surface: _rgba(0x18, 0x18, 0x1B),
    grid: _rgba(0xFA, 0xFA, 0xFA, 0x24),
    axis: _rgba(0x52, 0x52, 0x5B),
    text: _rgba(0xF4, 0xF4, 0xF5),
    textMuted: _rgba(0xA1, 0xA1, 0xAA),
    focus: _rgba(0x38, 0xBD, 0xF8),
    threshold: _rgba(0xF5, 0x9E, 0x0B),
    series: List<int>.unmodifiable(<int>[
      _rgba(0x38, 0xBD, 0xF8),
      _rgba(0x34, 0xD3, 0x99),
      _rgba(0xFB, 0xBF, 0x24),
      _rgba(0xA7, 0x8B, 0xFA),
      _rgba(0xFB, 0x71, 0x85),
      _rgba(0x94, 0xA3, 0xB8),
    ]),
  );

  static final NveChartPalette defaultLight = NveChartPalette(
    bg: _rgba(0xFF, 0xFF, 0xFF),
    surface: _rgba(0xF4, 0xF4, 0xF5),
    grid: _rgba(0x18, 0x18, 0x1B, 0x1E),
    axis: _rgba(0x71, 0x71, 0x7A),
    text: _rgba(0x18, 0x18, 0x1B),
    textMuted: _rgba(0x52, 0x52, 0x5B),
    focus: _rgba(0x02, 0x84, 0xC7),
    threshold: _rgba(0xB4, 0x53, 0x09),
    series: List<int>.unmodifiable(<int>[
      _rgba(0x02, 0x84, 0xC7),
      _rgba(0x05, 0x96, 0x69),
      _rgba(0xB4, 0x53, 0x09),
      _rgba(0x7C, 0x3A, 0xED),
      _rgba(0xE1, 0x1D, 0x48),
      _rgba(0x47, 0x55, 0x69),
    ]),
  );

  int colorRgba(NveChartColorSlot slot) => switch (slot) {
        NveChartColorSlot.series0 => series[0],
        NveChartColorSlot.series1 => series[1],
        NveChartColorSlot.series2 => series[2],
        NveChartColorSlot.series3 => series[3],
        NveChartColorSlot.series4 => series[4],
        NveChartColorSlot.series5 => series[5],
        NveChartColorSlot.bg => bg,
        NveChartColorSlot.surface => surface,
        NveChartColorSlot.grid => grid,
        NveChartColorSlot.axis => axis,
        NveChartColorSlot.text => text,
        NveChartColorSlot.textMuted => textMuted,
        NveChartColorSlot.focus => focus,
        NveChartColorSlot.threshold => threshold,
      };

  static NveChartPalette? decode(Uint8List bytes) {
    if (bytes.lengthInBytes != byteCount) {
      return null;
    }
    final bd = ByteData.sublistView(bytes);
    return NveChartPalette(
      bg: bd.getUint32(0, Endian.little),
      surface: bd.getUint32(4, Endian.little),
      grid: bd.getUint32(8, Endian.little),
      axis: bd.getUint32(12, Endian.little),
      text: bd.getUint32(16, Endian.little),
      textMuted: bd.getUint32(20, Endian.little),
      focus: bd.getUint32(24, Endian.little),
      threshold: bd.getUint32(28, Endian.little),
      series: List<int>.unmodifiable(<int>[
        for (var i = 0; i < 6; i++) bd.getUint32((8 + i) * 4, Endian.little),
      ]),
    );
  }

  Uint8List encode() {
    final out = Uint8List(byteCount);
    final bd = ByteData.sublistView(out);
    bd.setUint32(0, bg, Endian.little);
    bd.setUint32(4, surface, Endian.little);
    bd.setUint32(8, grid, Endian.little);
    bd.setUint32(12, axis, Endian.little);
    bd.setUint32(16, text, Endian.little);
    bd.setUint32(20, textMuted, Endian.little);
    bd.setUint32(24, focus, Endian.little);
    bd.setUint32(28, threshold, Endian.little);
    for (var i = 0; i < 6; i++) {
      bd.setUint32((8 + i) * 4, series[i], Endian.little);
    }
    return out;
  }
}
