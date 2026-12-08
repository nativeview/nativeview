/// Flat little-endian `u32`-word `nv.res.draw_list` encoder driven by single-source
/// [NvDrawOpcode] constants from `package:nativeview_canvas_flutter`.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_canvas_flutter/nativeview_canvas_flutter.dart';

import 'state.dart';

/// Encodes validated flat `nv.res.draw_list` payloads for [NvDrawListPainter] /
/// [NvCanvasTablePainter].
final class DrawListEncoder {
  DrawListEncoder() {
    _u32(0);
  }

  final List<int> _words = <int>[];
  final ByteData _scratch = ByteData(4);
  int _opCount = 0;

  void _u32(int v) {
    _words.add(v & 0xFFFFFFFF);
  }

  void _f32(double v) {
    _scratch.setFloat32(0, v, Endian.little);
    _words.add(_scratch.getUint32(0, Endian.little));
  }

  void clear(int rgba) {
    _u32(NvDrawOpcode.clear);
    _u32(rgba);
    _opCount++;
  }

  void fillRect(double x, double y, double w, double h, int rgba) {
    _u32(NvDrawOpcode.fillRect);
    _f32(x);
    _f32(y);
    _f32(w);
    _f32(h);
    _u32(rgba);
    _opCount++;
  }

  void fillRoundedRect(double x, double y, double w, double h, double radius, int rgba) {
    _u32(NvDrawOpcode.fillRoundedRect);
    _f32(x);
    _f32(y);
    _f32(w);
    _f32(h);
    _f32(math.max(0.0, radius));
    _u32(rgba);
    _opCount++;
  }

  void fillCircle(double cx, double cy, double radius, int rgba) {
    _u32(NvDrawOpcode.fillCircle);
    _f32(cx);
    _f32(cy);
    _f32(math.max(0.0, radius));
    _u32(rgba);
    _opCount++;
  }

  void strokeLine(double x0, double y0, double x1, double y1, double width, int rgba) {
    _u32(NvDrawOpcode.strokeLine);
    _f32(x0);
    _f32(y0);
    _f32(x1);
    _f32(y1);
    _f32(math.max(0.0, width));
    _u32(rgba);
    _opCount++;
  }

  void strokePolyline(List<(double, double)> points, double width, int rgba) {
    _u32(NvDrawOpcode.strokePolyline);
    _f32(math.max(0.0, width));
    _u32(rgba);
    _u32(points.length);
    for (final (px, py) in points) {
      _f32(px);
      _f32(py);
    }
    _opCount++;
  }

  void clipRect(double x, double y, double w, double h) {
    _u32(NvDrawOpcode.clipRect);
    _f32(x);
    _f32(y);
    _f32(w);
    _f32(h);
    _opCount++;
  }

  void restoreClip() {
    _u32(NvDrawOpcode.restoreClip);
    _opCount++;
  }

  /// Finalizes the flat-word buffer and returns `(bytes, metrics)`.
  (Uint8List, DrawListMetrics) finish() {
    _words[0] = _opCount & 0xFFFFFFFF;
    final out = Uint8List(_words.length * 4);
    final view = ByteData.sublistView(out);
    for (var i = 0; i < _words.length; i++) {
      view.setUint32(i * 4, _words[i], Endian.little);
    }
    final metrics = DrawListMetrics(
      opCount: _opCount,
      wordCount: _words.length,
      byteCount: out.lengthInBytes,
    );
    return (out, metrics);
  }
}
