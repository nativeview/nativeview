/// Standalone Flutter [StatefulWidget] (`NvSvg`) for rendering validated flat
/// `nv.res.svg_picture` buffers (or `<svg>` XML markup compiled once via `SvgClient`).
library;

import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

import 'markup_compiler_stub.dart' if (dart.library.ffi) 'markup_compiler_ffi.dart';
import 'picture_painter.dart';

/// Function that compiles `<svg>` XML markup into canonical `nv.res.svg_picture` bytes
/// (for example `SvgClient.parseMarkup`).
typedef SvgMarkupCompiler = Uint8List Function(String markup);

/// Standalone Flutter widget that renders a flat `nv.res.svg_picture` vector buffer directly onto
/// Flutter's [Canvas] via [NvSvgPicturePainter].
///
/// Accepts either precompiled canonical `nv.res.svg_picture` bytes ([NvSvg.new]) or `<svg>` XML
/// markup ([NvSvg.markup], compiled once and cached in widget state).
class NvSvg extends StatefulWidget {
  /// Renders precompiled canonical `nv.res.svg_picture` [pictureBytes].
  const NvSvg({
    super.key,
    required Uint8List this.pictureBytes,
    this.fit = BoxFit.contain,
    this.tint,
    this.opacity = 1.0,
    this.mirrorDirectional = false,
    this.width,
    this.height,
    this.semanticsLabel,
  })  : markup = null,
        compileMarkup = null;

  /// Compiles `<svg>` [markup] via [compileMarkup] (defaulting to `SvgClient().parseMarkup` on
  /// native `dart:ffi` platforms) and renders the resulting `nv.res.svg_picture` buffer.
  ///
  /// Compilation is cached in widget state and only re-runs when [markup] or [compileMarkup]
  /// changes.
  const NvSvg.markup({
    super.key,
    required String this.markup,
    this.compileMarkup,
    this.fit = BoxFit.contain,
    this.tint,
    this.opacity = 1.0,
    this.mirrorDirectional = false,
    this.width,
    this.height,
    this.semanticsLabel,
  }) : pictureBytes = null;

  /// Canonical little-endian `nv.res.svg_picture` bytes (when constructed via [NvSvg.new]).
  final Uint8List? pictureBytes;

  /// Raw `<svg>` XML markup (when constructed via [NvSvg.markup]).
  final String? markup;

  /// Optional markup compiler callback (for example `client.parseMarkup`).
  final SvgMarkupCompiler? compileMarkup;

  /// How to inscribe the SVG `viewBox` into the widget bounds (default: [BoxFit.contain]).
  final BoxFit fit;

  /// Optional color replacing `currentColor` paints (preserving their authored alpha).
  final Color? tint;

  /// Overall opacity multiplier in `[0.0, 1.0]`.
  final double opacity;

  /// Mirror horizontally when ambient [Directionality] is [TextDirection.rtl].
  final bool mirrorDirectional;

  /// Optional explicit width constraint.
  final double? width;

  /// Optional explicit height constraint.
  final double? height;

  /// Optional accessibility label exposed via [Semantics].
  final String? semanticsLabel;

  @override
  State<NvSvg> createState() => _NvSvgState();
}

int _packFlutterColorRgba(Color c) {
  final r = (c.r * 255.0).round().clamp(0, 255);
  final g = (c.g * 255.0).round().clamp(0, 255);
  final b = (c.b * 255.0).round().clamp(0, 255);
  final a = (c.a * 255.0).round().clamp(0, 255);
  return r | (g << 8) | (b << 16) | (a << 24);
}

class _NvSvgState extends State<NvSvg> {
  final NvSvgPicturePainter _painter = NvSvgPicturePainter();
  Uint8List? _resolvedBytes;

  @override
  void initState() {
    super.initState();
    _resolveSource();
  }

  @override
  void didUpdateWidget(covariant NvSvg oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(widget.pictureBytes, oldWidget.pictureBytes) ||
        widget.markup != oldWidget.markup ||
        widget.compileMarkup != oldWidget.compileMarkup) {
      _resolveSource();
    }
  }

  void _resolveSource() {
    if (widget.pictureBytes != null) {
      _resolvedBytes = widget.pictureBytes;
      return;
    }
    final src = widget.markup;
    if (src == null || src.isEmpty) {
      _resolvedBytes = null;
      return;
    }
    try {
      final compiler = widget.compileMarkup ?? defaultCompileSvgMarkup;
      final compiled = compiler(src);
      _resolvedBytes = compiled.isEmpty ? null : compiled;
    } catch (_) {
      _resolvedBytes = null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final isRtl = widget.mirrorDirectional &&
        Directionality.maybeOf(context) == TextDirection.rtl;
    final tintPacked = widget.tint != null ? _packFlutterColorRgba(widget.tint!) : null;
    final clampedOpacity = widget.opacity.isFinite ? widget.opacity.clamp(0.0, 1.0) : 1.0;

    Widget child = CustomPaint(
      painter: _NvSvgCanvasPainter(
        painter: _painter,
        bytes: _resolvedBytes,
        fit: widget.fit,
        tintPacked: tintPacked,
        mirror: isRtl,
      ),
      size: Size(widget.width ?? 0.0, widget.height ?? 0.0),
    );

    if (widget.width != null || widget.height != null) {
      child = SizedBox(width: widget.width, height: widget.height, child: child);
    }

    if (clampedOpacity < 1.0) {
      child = Opacity(opacity: clampedOpacity, child: child);
    }

    if (widget.semanticsLabel != null) {
      child = Semantics(
        label: widget.semanticsLabel,
        image: true,
        child: child,
      );
    }

    return child;
  }
}

final class _NvSvgCanvasPainter extends CustomPainter {
  _NvSvgCanvasPainter({
    required this.painter,
    required this.bytes,
    required this.fit,
    required this.tintPacked,
    required this.mirror,
  });

  final NvSvgPicturePainter painter;
  final Uint8List? bytes;
  final BoxFit fit;
  final int? tintPacked;
  final bool mirror;

  @override
  void paint(Canvas canvas, Size size) {
    final data = bytes;
    if (data == null || data.isEmpty || size.width <= 0 || size.height <= 0) return;
    if (fit == BoxFit.contain) {
      painter.paint(
        canvas,
        Offset.zero & size,
        data,
        tint: tintPacked,
        mirror: mirror,
      );
      return;
    }
    if (data.length < 28) return;
    final bd = ByteData.sublistView(data, 0, 28);
    final vbW = bd.getFloat32(20, Endian.little);
    final vbH = bd.getFloat32(24, Endian.little);
    if (!vbW.isFinite || !vbH.isFinite || vbW <= 1e-6 || vbH <= 1e-6) return;

    final fitted = applyBoxFit(fit, Size(vbW, vbH), size);
    final dst = Alignment.center.inscribe(fitted.destination, Offset.zero & size);
    canvas.save();
    canvas.clipRect(Offset.zero & size);
    if (fit == BoxFit.fill) {
      final sx = size.width / vbW;
      final sy = size.height / vbH;
      final uniformScale = sx < sy ? sx : sy;
      if (uniformScale > 0) {
        canvas.scale(sx / uniformScale, sy / uniformScale);
        painter.paint(
          canvas,
          Rect.fromLTWH(0, 0, vbW * uniformScale, vbH * uniformScale),
          data,
          tint: tintPacked,
          mirror: mirror,
        );
      }
    } else {
      painter.paint(
        canvas,
        dst,
        data,
        tint: tintPacked,
        mirror: mirror,
      );
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(covariant _NvSvgCanvasPainter oldDelegate) {
    return !identical(oldDelegate.bytes, bytes) ||
        oldDelegate.fit != fit ||
        oldDelegate.tintPacked != tintPacked ||
        oldDelegate.mirror != mirror;
  }
}
