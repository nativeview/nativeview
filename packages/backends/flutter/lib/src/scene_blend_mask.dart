/// `Visual.mixBlendMode` (`BlendMode`) and `Visual.maskImage` (`nv.res.mask_image`) rendering
/// helpers for [NvScenePainter]: maps all 17 CSS blend modes onto `ui.BlendMode`, builds
/// linear/radial/conic/image mask shaders with exact Rec.709 premultiplied luminance-to-alpha
/// stops for `MaskMode.luminance`, and keeps zero per-node `Paint` allocations in steady state.
library;

import 'dart:async' show Completer;
import 'dart:convert' show base64Decode;
import 'dart:io' show File;
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable;
import 'package:flutter/rendering.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_effects.dart' show NvBoxShapePaths, NvFilterChain, nvBoxShapePath, nvPaintFilterChainCanvas;
import 'scene_tree.dart';

/// Maps all 17 `NvBlendMode` discriminants (`0..=16`) to `ui.BlendMode`.
ui.BlendMode nvUiBlendMode(int raw) => switch (raw) {
      NvBlendMode.multiply => ui.BlendMode.multiply,
      NvBlendMode.screen => ui.BlendMode.screen,
      NvBlendMode.overlay => ui.BlendMode.overlay,
      NvBlendMode.darken => ui.BlendMode.darken,
      NvBlendMode.lighten => ui.BlendMode.lighten,
      NvBlendMode.colorDodge => ui.BlendMode.colorDodge,
      NvBlendMode.colorBurn => ui.BlendMode.colorBurn,
      NvBlendMode.hardLight => ui.BlendMode.hardLight,
      NvBlendMode.softLight => ui.BlendMode.softLight,
      NvBlendMode.difference => ui.BlendMode.difference,
      NvBlendMode.exclusion => ui.BlendMode.exclusion,
      NvBlendMode.hue => ui.BlendMode.hue,
      NvBlendMode.saturation => ui.BlendMode.saturation,
      NvBlendMode.color => ui.BlendMode.color,
      NvBlendMode.luminosity => ui.BlendMode.luminosity,
      NvBlendMode.plusLighter => ui.BlendMode.plus,
      _ => ui.BlendMode.srcOver,
    };

/// Zero-copy decode of `Visual.maskImage` (`nv.res.mask_image`) for [row] (`null` when unset or invalid).
NvMaskImageView? nvDecodeNodeMaskImage(NvSceneResources? res, TableReader v, int row) {
  if (res == null) return null;
  final id = v.resource(row, VisualTable.maskImage);
  if (id == 0) return null;
  final bytes = res.payload(id, expectedKind: VisualTable.maskImageResourceKind);
  return bytes == null ? null : NvMaskImageView.tryDecode(bytes);
}

/// Converts packed RGBA8888 stop color into a `DstIn` alpha-channel mask color.
/// Under `MaskMode.luminance`, applies exact CSS Masking L1 `a_out = (0.2126*R + 0.7152*G + 0.0722*B) * A`
/// (linear in premultiplied RGB so gradient interpolation matches Skia `SkLumaColorFilter` exactly).
Color nvMaskStopColor(int rgba, {required bool luminance}) {
  final a = (rgba >>> 24) & 0xFF;
  if (!luminance) return Color.fromARGB(a, 0, 0, 0);
  final r = rgba & 0xFF;
  final g = (rgba >>> 8) & 0xFF;
  final b = (rgba >>> 16) & 0xFF;
  final luma = ((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0)).round().clamp(0, 255);
  return Color.fromARGB(luma, 0, 0, 0);
}

/// Builds a `ui.Shader` for a validated `NvMaskImageView` covering [rect].
/// Set [localCoords] to `true` for `ShaderMaskLayer` (maskRect-local coordinates) and `false` for raw `Canvas`.
ui.Shader? nvBuildMaskShader(
  NvMaskImageView mask,
  Rect rect, {
  bool localCoords = false,
  NvMaskImageCache? imageCache,
}) {
  if (rect.width <= 0.0 || rect.height <= 0.0) return null;
  final ox = localCoords ? 0.0 : rect.left;
  final oy = localCoords ? 0.0 : rect.top;
  final w = rect.width, h = rect.height;
  final lum = mask.mode == nvMaskModeLuminance;

  if (mask.tag == nvMaskImageTagImage) {
    final uri = mask.uri;
    if (uri == null || imageCache == null) return null;
    final img = imageCache.lookupOrLoad(uri, luminance: lum);
    if (img == null || img.width <= 0 || img.height <= 0) return null;
    final sx = w / img.width, sy = h / img.height;
    final m4 = Float64List.fromList(<double>[
      sx, 0, 0, 0, //
      0, sy, 0, 0, //
      0, 0, 1, 0, //
      ox, oy, 0, 1,
    ]);
    return ui.ImageShader(img, TileMode.clamp, TileMode.clamp, m4);
  }

  final n = mask.stopCount;
  if (n < 2) return null;
  final colors = List<Color>.generate(n, (i) => nvMaskStopColor(mask.stopColor(i), luminance: lum), growable: false);
  final offsets = List<double>.generate(n, mask.stopOffset, growable: false);

  switch (mask.tag) {
    case nvMaskImageTagLinear:
      final rad = mask.angleDeg * math.pi / 180.0;
      final dx = math.sin(rad), dy = -math.cos(rad);
      final halfLen = (dx.abs() * w + dy.abs() * h) * 0.5;
      final cx = ox + w * 0.5, cy = oy + h * 0.5;
      return ui.Gradient.linear(
        Offset(cx - dx * halfLen, cy - dy * halfLen),
        Offset(cx + dx * halfLen, cy + dy * halfLen),
        colors,
        offsets,
        TileMode.clamp,
      );

    case nvMaskImageTagRadial:
      final cx = ox + mask.cx * w, cy = oy + mask.cy * h;
      final rx = mask.rx * w * 0.5, ry = mask.ry * h * 0.5;
      if (rx <= 1e-6 || ry <= 1e-6) {
        final c = colors.last;
        return ui.Gradient.linear(Offset(ox, oy), Offset(ox + w, oy), <Color>[c, c], const <double>[0.0, 1.0]);
      }
      final r = math.max(rx, ry);
      Float64List? m4;
      if ((rx - ry).abs() > 1e-4 && r > 0.0) {
        final sx = rx / r, sy = ry / r;
        m4 = Float64List.fromList(<double>[
          sx, 0, 0, 0, //
          0, sy, 0, 0, //
          0, 0, 1, 0, //
          cx * (1.0 - sx), cy * (1.0 - sy), 0, 1,
        ]);
      }
      return ui.Gradient.radial(Offset(cx, cy), r, colors, offsets, TileMode.clamp, m4);

    case nvMaskImageTagConic:
      final cx = ox + mask.cx * w, cy = oy + mask.cy * h;
      // Flutter sweep starts at 3 o'clock CW; CSS conic 0° starts at 12 o'clock CW.
      final rot = mask.startAngleRad - math.pi * 0.5;
      final cosR = math.cos(rot), sinR = math.sin(rot);
      final m4 = Float64List.fromList(<double>[
        cosR, sinR, 0, 0, //
        -sinR, cosR, 0, 0, //
        0, 0, 1, 0, //
        cx - (cosR * cx - sinR * cy), cy - (sinR * cx + cosR * cy), 0, 1,
      ]);
      return ui.Gradient.sweep(Offset(cx, cy), colors, offsets, TileMode.clamp, 0.0, 2.0 * math.pi, m4);

    default:
      return null;
  }
}

/// Whether [mask] is a zero-`saveLayer` subtractive shape cutout (`NV_MASK_IMAGE_TAG_CUTOUT`).
bool nvIsCutoutMask(NvMaskImageView? mask) => mask != null && mask.tag == nvMaskImageTagCutout;

/// Whether a cutout [mask] also clips paint to the node's border box.
bool nvCutoutClipsToBox(NvMaskImageView mask) => (mask.cutoutFlags & nvMaskCutoutFlagClipToBox) != 0;

({List<Path> clips, Rect enclosing}) _buildCutoutClips(
  NvMaskImageView mask,
  Rect rect,
  Rect baseEnclosing, {
  NvBoxShapeResolver? boxShapes,
  NvBoxShapePaths? shapeCache,
}) {
  if (!nvIsCutoutMask(mask) || rect.width <= 0.0 || rect.height <= 0.0 || boxShapes == null) {
    return (clips: const <Path>[], enclosing: baseEnclosing);
  }
  final holes = <Path>[];
  var enclosing = baseEnclosing.expandToInclude(rect);
  for (var i = 0; i < mask.cutoutCount; i++) {
    final bytes = mask.cutoutShapeBytes(i);
    if (bytes.isEmpty) continue;
    final hole = shapeCache != null
        ? shapeCache.resolve(boxShapes, bytes, rect)
        : nvBoxShapePath(boxShapes, bytes, rect);
    if (hole == null) continue;
    final hb = hole.getBounds();
    if (hb.isFinite && !hb.isEmpty) {
      enclosing = enclosing.expandToInclude(hb);
    }
    holes.add(hole);
  }
  if (holes.isEmpty) {
    return (clips: const <Path>[], enclosing: enclosing);
  }
  enclosing = enclosing.inflate(4.0);
  final clips = <Path>[
    for (final hole in holes)
      Path()
        ..fillType = PathFillType.evenOdd
        ..addRect(enclosing)
        ..addPath(hole, Offset.zero),
  ];
  return (clips: clips, enclosing: enclosing);
}

/// Builds one `EvenOdd(enclosing, cutout_i)` inverse clip [Path] per valid cutout shape (De Morgan
/// intersection: overlapping cutouts stay punched out, zero offscreen layer). Always expands
/// [enclosing] to contain `rect ∪ union(hole_bounds)` so protruding holes never invert outside.
List<Path> nvBuildCutoutClipPaths(
  NvMaskImageView mask,
  Rect rect,
  Rect enclosing, {
  NvBoxShapeResolver? boxShapes,
  NvBoxShapePaths? shapeCache,
}) =>
    _buildCutoutClips(mask, rect, enclosing, boxShapes: boxShapes, shapeCache: shapeCache).clips;

/// Applies `Visual.maskImage` inside a composited [PaintingContext]: zero `ShaderMaskLayer` for
/// `NV_MASK_IMAGE_TAG_CUTOUT` (chained `EvenOdd` `pushClipPath`s), `ShaderMaskLayer` otherwise.
void nvPushMaskLayer(
  PaintingContext pc,
  NvMaskImageView? maskImage,
  Rect rect, {
  required NvMaskImageCache imageCache,
  required NvBoxShapeResolver? boxShapes,
  required NvBoxShapePaths shapeCache,
  required PaintingContextCallback paintChild,
}) {
  if (maskImage == null) {
    paintChild(pc, Offset.zero);
    return;
  }
  if (nvIsCutoutMask(maskImage)) {
    final clipToBox = nvCutoutClipsToBox(maskImage);
    final baseEnclosing = clipToBox ? rect : rect.inflate(16384.0);
    final built = _buildCutoutClips(
      maskImage,
      rect,
      baseEnclosing,
      boxShapes: boxShapes,
      shapeCache: shapeCache,
    );
    final clips = built.clips;
    final enclosing = built.enclosing;
    void pushAt(PaintingContext c, int idx) {
      if (idx >= clips.length) {
        paintChild(c, Offset.zero);
        return;
      }
      c.pushClipPath(true, Offset.zero, enclosing, clips[idx], (cc, _) => pushAt(cc, idx + 1));
    }
    if (clipToBox) {
      pc.pushClipRect(true, Offset.zero, rect, clips.isEmpty ? paintChild : (c, _) => pushAt(c, 0));
    } else if (clips.isEmpty) {
      paintChild(pc, Offset.zero);
    } else {
      pushAt(pc, 0);
    }
    return;
  }
  final maskShader = nvBuildMaskShader(maskImage, rect, localCoords: true, imageCache: imageCache);
  if (maskShader != null) {
    pc.pushLayer(
      ShaderMaskLayer(shader: maskShader, maskRect: rect, blendMode: BlendMode.dstIn),
      paintChild,
      Offset.zero,
      childPaintBounds: rect,
    );
  } else {
    paintChild(pc, Offset.zero);
  }
}

/// Wraps [paintContent] with `opacity`, `mix-blend-mode`, `transform`, `clip-path`, `mask-image`,
/// and `filter` on a raw [Canvas] in CSS effect order (`opacity`/`blend` -> `transform` -> `clip`
/// -> `mask` -> `filter` -> content), reusing [blendPaint], [maskSavePaint], [maskPaint], and [filterPaint].
void nvPaintCanvasEffects(
  Canvas canvas,
  Rect rect, {
  required double opacity,
  required int blendMode,
  required Float64List? pushMatrix,
  required Path? clipShapePath,
  required NvFilterChain? filter,
  required NvMaskImageView? maskImage,
  required NvMaskImageCache imageCache,
  NvBoxShapeResolver? boxShapes,
  NvBoxShapePaths? shapeCache,
  required Paint blendPaint,
  required Paint maskSavePaint,
  required Paint maskPaint,
  required Paint filterPaint,
  required void Function() paintContent,
}) {
  final hasBlend = blendMode != NvBlendMode.normal;
  var saves = 0;
  if (hasBlend || opacity < 0.999) {
    blendPaint
      ..color = Color.fromRGBO(0, 0, 0, opacity)
      ..blendMode = nvUiBlendMode(blendMode);
    canvas.saveLayer(null, blendPaint);
    saves++;
  }
  if (pushMatrix != null) { canvas..save()..transform(pushMatrix); saves++; }
  if (clipShapePath != null) { canvas..save()..clipPath(clipShapePath); saves++; }
  void paintFiltered() => nvPaintFilterChainCanvas(canvas, filterPaint, filter, paintContent);
  final mask = maskImage;
  if (mask != null && nvIsCutoutMask(mask)) {
    final clipToBox = nvCutoutClipsToBox(mask);
    final localClip = canvas.getLocalClipBounds();
    final baseEnclosing = clipToBox
        ? rect
        : ((localClip.isFinite && !localClip.isEmpty) ? localClip.expandToInclude(rect) : rect.inflate(16384.0));
    final built = _buildCutoutClips(mask, rect, baseEnclosing, boxShapes: boxShapes, shapeCache: shapeCache);
    if (clipToBox || built.clips.isNotEmpty) {
      canvas.save();
      if (clipToBox) canvas.clipRect(rect);
      for (final clip in built.clips) {
        canvas.clipPath(clip);
      }
      paintFiltered();
      canvas.restore();
    } else {
      paintFiltered();
    }
  } else {
    final maskShader = mask == null ? null : nvBuildMaskShader(mask, rect, localCoords: false, imageCache: imageCache);
    if (maskShader != null) {
      canvas.saveLayer(rect, maskSavePaint..color = const Color(0xFFFFFFFF));
      paintFiltered();
      canvas.drawRect(rect, maskPaint..shader = maskShader);
      maskPaint.shader = null;
      canvas.restore();
    } else {
      paintFiltered();
    }
  }
  for (; saves > 0; saves--) { canvas.restore(); }
}

final class _MaskImageNotifier extends ChangeNotifier {
  void notify() => notifyListeners();
}

/// Bounded asynchronous LRU image cache for `MaskImageKind.image` (`data:` / `file://`) masks.
/// Caches failed lookups negatively (`null`) and notifies [repaint] listeners when async decodes complete.
final class NvMaskImageCache {
  final Map<(String, bool), ui.Image?> _ready = <(String, bool), ui.Image?>{};
  final Set<(String, bool)> _inflight = <(String, bool)>{};
  final _MaskImageNotifier _repaint = _MaskImageNotifier();
  int _generation = 0;
  bool _disposed = false;

  Listenable get repaint => _repaint;

  ui.Image? lookupOrLoad(String uri, {required bool luminance}) {
    final key = (uri, luminance);
    if (_ready.containsKey(key)) {
      final hit = _ready.remove(key);
      _ready[key] = hit;
      return hit;
    }
    if (!_inflight.add(key)) return null;
    final gen = _generation;
    _decodeAsync(uri, luminance).then((img) {
      if (_disposed || gen != _generation) {
        img?.dispose();
        return;
      }
      _inflight.remove(key);
      if (_ready.length >= 64) {
        final first = _ready.keys.first;
        _ready.remove(first)?.dispose();
      }
      _ready.remove(key)?.dispose();
      _ready[key] = img;
      // Notify attached RenderObject / listeners so static frames repaint with the decoded mask.
      if (img != null) _repaint.notify();
    });
    return null;
  }

  Future<ui.Image?> _decodeAsync(String uri, bool luminance) async {
    try {
      Uint8List? bytes;
      final lower = uri.toLowerCase();
      if (lower.startsWith('data:')) {
        final comma = uri.indexOf(',');
        if (comma > 0 && lower.substring(0, comma).contains(';base64')) {
          bytes = base64Decode(uri.substring(comma + 1));
        }
      } else if (lower.startsWith('file://')) {
        bytes = await File.fromUri(Uri.parse(uri)).readAsBytes();
      }
      if (bytes == null || bytes.isEmpty) return null;
      final codec = await ui.instantiateImageCodec(bytes);
      final frame = await codec.getNextFrame();
      codec.dispose();
      final img = frame.image;
      if (!luminance) return img;
      final bd = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      final w = img.width, h = img.height;
      img.dispose();
      if (bd == null) return null;
      final px = bd.buffer.asUint8List(bd.offsetInBytes, bd.lengthInBytes);
      final out = Uint8List(w * h * 4);
      for (var i = 0; i < px.length; i += 4) {
        final luma = ((0.2126 * px[i] + 0.7152 * px[i + 1] + 0.0722 * px[i + 2]) * (px[i + 3] / 255.0))
            .round()
            .clamp(0, 255);
        out[i + 3] = luma;
      }
      final completer = Completer<ui.Image>();
      ui.decodeImageFromPixels(out, w, h, ui.PixelFormat.rgba8888, completer.complete);
      return await completer.future;
    } catch (_) {
      return null;
    }
  }

  void clear() {
    _generation++;
    for (final img in _ready.values) {
      img?.dispose();
    }
    _ready.clear();
    _inflight.clear();
  }

  void dispose() {
    _disposed = true;
    clear();
    _repaint.dispose();
  }
}
