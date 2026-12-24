/// Standalone Flutter [NvImage] widget backed by [NvSceneImageCache] and [ImageCanvasPainter]
/// with zero NativeView scene or controller dependency.
library;

import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart';

import 'canvas_painter.dart';
import 'scene_image_cache.dart';

/// Standalone image widget rendering URLs (`asset://`, `data:`, `file://`) or inline encoded
/// bytes with shared [NvFraming] placement, sampling, optional tint, and semantics.
final class NvImage extends StatefulWidget {
  /// Displays an image from a URL (`asset://`, `data:`, `file://`).
  const NvImage.url(
    String url, {
    this.alt = '',
    this.fit = NvImageFit.cover,
    this.framing,
    this.sampling = NvImageSampling.auto,
    this.tint,
    this.borderRadius = 0.0,
    this.cache,
    super.key,
  })  : url = url,
        bytes = null;

  /// Displays an image from inline encoded image bytes (PNG, JPEG, WebP, GIF).
  const NvImage.bytes(
    Uint8List bytes, {
    this.alt = '',
    this.fit = NvImageFit.cover,
    this.framing,
    this.sampling = NvImageSampling.auto,
    this.tint,
    this.borderRadius = 0.0,
    this.cache,
    super.key,
  })  : bytes = bytes,
        url = null;

  /// URL source when constructed with [NvImage.url].
  final String? url;

  /// Inline encoded bytes when constructed with [NvImage.bytes].
  final Uint8List? bytes;

  /// Accessible alternative text.
  final String alt;

  /// Object-fit mode (`NvImageFit.*`), used when [framing] is omitted.
  final int fit;

  /// Optional full [NvFraming] (fit, object position, view box).
  final NvFraming? framing;

  /// Texture resampling mode (`NvImageSampling.*`).
  final int sampling;

  /// Optional template tint color (`BlendMode.srcIn`).
  final Color? tint;

  /// Optional clip corner radius.
  final double borderRadius;

  /// Optional backing [NvSceneImageCache] (defaults to a shared module instance).
  final NvSceneImageCache? cache;

  static final NvSceneImageCache _defaultCache = NvSceneImageCache();

  @override
  State<NvImage> createState() => _NvImageState();
}

final class _NvImageState extends State<NvImage> {
  static final ImageCanvasPainter _painter = ImageCanvasPainter();
  static int _nextBytesId = 0;

  String? _bytesKey;

  NvSceneImageCache get _cache => widget.cache ?? NvImage._defaultCache;

  void _syncBytesKey(Uint8List? oldBytes, Uint8List? newBytes) {
    if (!identical(oldBytes, newBytes)) {
      if (_bytesKey != null) {
        _cache.evict(_bytesKey!);
        _bytesKey = null;
      }
      if (newBytes != null && newBytes.isNotEmpty) {
        _bytesKey = 'nv-standalone-bytes:${++_nextBytesId}';
      }
    }
  }

  @override
  void initState() {
    super.initState();
    _syncBytesKey(null, widget.bytes);
  }

  @override
  void didUpdateWidget(covariant NvImage oldWidget) {
    super.didUpdateWidget(oldWidget);
    _syncBytesKey(oldWidget.bytes, widget.bytes);
  }

  @override
  void dispose() {
    if (_bytesKey != null) {
      _cache.evict(_bytesKey!);
      _bytesKey = null;
    }
    super.dispose();
  }

  void _onDecoded() {
    if (mounted) {
      setState(() {});
    }
  }

  ui.Image? _resolveImage() {
    final bytes = widget.bytes;
    if (bytes != null) {
      if (bytes.isEmpty || _bytesKey == null) return null;
      return _cache.resolveOrRequest(
        _bytesKey!,
        onDecoded: _onDecoded,
        decode: () => NvSceneImageCache.decodeEncodedBytes(Uint8List.fromList(bytes)),
      );
    }
    final url = widget.url;
    if (url == null || url.isEmpty) return null;
    return _cache.resolveOrRequest(url, onDecoded: _onDecoded);
  }

  @override
  Widget build(BuildContext context) {
    final resolved = _resolveImage();
    final framing = widget.framing ?? NvFraming(widget.fit);

    return Semantics(
      image: true,
      label: widget.alt.isNotEmpty ? widget.alt : null,
      child: CustomPaint(
        painter: _NvImageCustomPainter(
          painter: _painter,
          image: resolved,
          framing: framing,
          sampling: widget.sampling,
          tint: widget.tint,
          borderRadius: widget.borderRadius,
        ),
        size: Size.infinite,
      ),
    );
  }
}

final class _NvImageCustomPainter extends CustomPainter {
  const _NvImageCustomPainter({
    required this.painter,
    required this.image,
    required this.framing,
    required this.sampling,
    required this.tint,
    required this.borderRadius,
  });

  final ImageCanvasPainter painter;
  final ui.Image? image;
  final NvFraming framing;
  final int sampling;
  final Color? tint;
  final double borderRadius;

  @override
  void paint(Canvas canvas, Size size) {
    final img = image;
    if (img == null) return;
    painter.paint(
      canvas: canvas,
      rect: Offset.zero & size,
      image: img,
      framing: framing,
      sampling: sampling,
      tint: tint,
      borderRadius: borderRadius,
    );
  }

  @override
  bool shouldRepaint(_NvImageCustomPainter oldDelegate) =>
      !identical(oldDelegate.image, image) ||
      oldDelegate.framing != framing ||
      oldDelegate.sampling != sampling ||
      oldDelegate.tint != tint ||
      oldDelegate.borderRadius != borderRadius;
}
