/// Deterministic offline procedural PNG presets, fit/sampling/tint options, and configuration
/// state for the web-safe Flutter `nv.image` showcase.
library;

import 'dart:convert' show base64;
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show Size;

import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

/// Packs RGBA channels (`r` in low byte) matching `ColorRgba::to_u32()` / `nvColor`.
int packRgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Dark slate backdrop behind every image viewport.
final int stageBackdropRgba = packRgba(11, 17, 32);

enum ImagePreset {
  landscapeBands('Landscape 2:1', 64, 32, 'Landscape 2:1 color bands (64x32)'),
  portraitBars('Portrait 1:2', 32, 64, 'Portrait 1:2 color bars (32x64)'),
  pixelSprite('8x8 Sprite', 8, 8, '8x8 pixel-art gem sprite'),
  alphaBadge('Alpha Badge', 32, 32, 'Alpha-transparent diamond badge (32x32)');

  const ImagePreset(this.label, this.width, this.height, this.altSubject);
  final String label;
  final int width;
  final int height;
  final String altSubject;

  ImagePresetAsset get asset => _presetAssets[this] ??= _buildPresetAsset(this);
}

final Map<ImagePreset, ImagePresetAsset> _presetAssets = <ImagePreset, ImagePresetAsset>{};

final class ImagePresetAsset {
  const ImagePresetAsset({
    required this.width,
    required this.height,
    required this.pngBytes,
    required this.dataUri,
    required this.encodedResource,
    required this.uriResource,
  });

  final int width;
  final int height;
  final Uint8List pngBytes;
  final String dataUri;
  final Uint8List encodedResource;
  final Uint8List uriResource;
}

enum FitOption {
  cover('Cover', NvImageFit.cover),
  contain('Contain', NvImageFit.contain),
  fill('Fill', NvImageFit.fill),
  none('None', NvImageFit.none),
  scaleDown('ScaleDown', NvImageFit.scaleDown);

  const FitOption(this.label, this.value);
  final String label;
  final int value;
}

enum SamplingOption {
  auto('Auto', NvImageSampling.auto),
  nearest('Nearest', NvImageSampling.nearest),
  linear('Linear', NvImageSampling.linear),
  high('High', NvImageSampling.high);

  const SamplingOption(this.label, this.value);
  final String label;
  final int value;
}

enum TintOption {
  original('Original', null),
  cyan('Cyan', 0xFFF8BD38),
  amber('Amber', 0xFF24BFFB),
  rose('Rose', 0xFF5E3FF4);

  const TintOption(this.label, this.rgba);
  final String label;
  final int? rgba;
}

enum StageShapeOption {
  landscape('240x150', Size(240, 150)),
  square('180x180', Size(180, 180)),
  portrait('130x190', Size(130, 190)),
  compact('48x48', Size(48, 48));

  const StageShapeOption(this.label, this.size);
  final String label;
  final Size size;
}

final class ImageShowcaseConfig {
  const ImageShowcaseConfig({
    this.preset = ImagePreset.landscapeBands,
    this.fit = FitOption.contain,
    this.sampling = SamplingOption.auto,
    this.tint = TintOption.original,
    this.stage = StageShapeOption.square,
    this.rounded = false,
  });

  final ImagePreset preset;
  final FitOption fit;
  final SamplingOption sampling;
  final TintOption tint;
  final StageShapeOption stage;
  final bool rounded;

  double get cornerRadius => rounded ? 18.0 : 0.0;

  String get altText =>
      '${preset.altSubject} — ${fit.label} / ${sampling.label} / ${tint.label}';

  ImageShowcaseConfig copyWith({
    ImagePreset? preset,
    FitOption? fit,
    SamplingOption? sampling,
    TintOption? tint,
    StageShapeOption? stage,
    bool? rounded,
  }) =>
      ImageShowcaseConfig(
        preset: preset ?? this.preset,
        fit: fit ?? this.fit,
        sampling: sampling ?? this.sampling,
        tint: tint ?? this.tint,
        stage: stage ?? this.stage,
        rounded: rounded ?? this.rounded,
      );
}

ImagePresetAsset _buildPresetAsset(ImagePreset preset) {
  final rgba = _generatePresetRgba(preset);
  final png = encodeRgbaPng(preset.width, preset.height, rgba);
  final uri = 'data:image/png;base64,${base64.encode(png)}';
  return ImagePresetAsset(
    width: preset.width,
    height: preset.height,
    pngBytes: png,
    dataUri: uri,
    encodedResource: encodeImageBytes(png),
    uriResource: encodeImageUrl(uri),
  );
}

Uint8List _generatePresetRgba(ImagePreset preset) {
  final w = preset.width;
  final h = preset.height;
  final out = Uint8List(w * h * 4);
  void put(int x, int y, int r, int g, int b, int a) {
    final i = (y * w + x) * 4;
    out[i] = r;
    out[i + 1] = g;
    out[i + 2] = b;
    out[i + 3] = a;
  }

  switch (preset) {
    case ImagePreset.landscapeBands:
      for (var y = 0; y < h; y++) {
        for (var x = 0; x < w; x++) {
          if (x < 8) {
            put(x, y, 249, 115, 22, 255);
          } else if (x >= w - 8) {
            put(x, y, 168, 85, 247, 255);
          } else if (y == h ~/ 2 || x == w ~/ 2) {
            put(x, y, 248, 250, 252, 255);
          } else if (y < h ~/ 2 && x < w ~/ 2) {
            put(x, y, 16, 185, 129, 255);
          } else if (y < h ~/ 2) {
            put(x, y, 56, 189, 248, 255);
          } else if (x < w ~/ 2) {
            put(x, y, 251, 191, 36, 255);
          } else {
            put(x, y, 244, 63, 94, 255);
          }
        }
      }
    case ImagePreset.portraitBars:
      for (var y = 0; y < h; y++) {
        for (var x = 0; x < w; x++) {
          if (y < 8) {
            put(x, y, 250, 204, 21, 255);
          } else if (y >= h - 8) {
            put(x, y, 236, 72, 153, 255);
          } else {
            final band = (x * 4) ~/ w;
            if (band == 0) {
              put(x, y, 34, 211, 238, 255);
            } else if (band == 1) {
              put(x, y, 99, 102, 241, 255);
            } else if (band == 2) {
              put(x, y, 52, 211, 153, 255);
            } else {
              put(x, y, 251, 146, 60, 255);
            }
          }
        }
      }
    case ImagePreset.pixelSprite:
      const grid = <List<int>>[
        <int>[0, 0, 1, 1, 1, 1, 0, 0],
        <int>[0, 1, 2, 2, 3, 3, 1, 0],
        <int>[1, 2, 4, 2, 3, 4, 3, 1],
        <int>[1, 2, 2, 4, 4, 3, 3, 1],
        <int>[1, 3, 3, 4, 4, 2, 2, 1],
        <int>[1, 3, 4, 3, 2, 4, 2, 1],
        <int>[0, 1, 3, 3, 2, 2, 1, 0],
        <int>[0, 0, 1, 1, 1, 1, 0, 0],
      ];
      for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
          switch (grid[y][x]) {
            case 1:
              put(x, y, 30, 41, 59, 255);
            case 2:
              put(x, y, 56, 189, 248, 255);
            case 3:
              put(x, y, 244, 63, 94, 255);
            case 4:
              put(x, y, 250, 204, 21, 255);
            default:
              put(x, y, 248, 250, 252, 255);
          }
        }
      }
    case ImagePreset.alphaBadge:
      final half = w ~/ 2;
      for (var y = 0; y < h; y++) {
        for (var x = 0; x < w; x++) {
          final dist = (x - half).abs() + (y - half).abs();
          if (dist <= 6) {
            put(x, y, 248, 250, 252, 255);
          } else if (dist <= 12) {
            put(x, y, 226, 232, 240, 255);
          } else if (dist <= 14) {
            put(x, y, 148, 163, 184, 220);
          } else {
            put(x, y, 0, 0, 0, 0);
          }
        }
      }
  }
  return out;
}

/// Web-safe pure-Dart RFC-2083 PNG encoder using uncompressed RFC-1950/1951 zlib stored blocks.
Uint8List encodeRgbaPng(int width, int height, Uint8List rgba) {
  final rowBytes = width * 4;
  final raw = Uint8List(height * (rowBytes + 1));
  for (var y = 0; y < height; y++) {
    raw[y * (rowBytes + 1)] = 0;
    raw.setRange(
      y * (rowBytes + 1) + 1,
      (y + 1) * (rowBytes + 1),
      rgba,
      y * rowBytes,
    );
  }

  final zlib = BytesBuilder(copy: false)
    ..addByte(0x78)
    ..addByte(0x01);
  var pos = 0;
  while (pos < raw.length) {
    final chunk = math.min(65535, raw.length - pos);
    final isFinal = (pos + chunk) >= raw.length;
    zlib.addByte(isFinal ? 0x01 : 0x00);
    final nlen = (~chunk) & 0xFFFF;
    zlib
      ..addByte(chunk & 0xFF)
      ..addByte((chunk >> 8) & 0xFF)
      ..addByte(nlen & 0xFF)
      ..addByte((nlen >> 8) & 0xFF)
      ..add(Uint8List.sublistView(raw, pos, pos + chunk));
    pos += chunk;
  }
  var s1 = 1;
  var s2 = 0;
  for (var i = 0; i < raw.length; i++) {
    s1 = (s1 + raw[i]) % 65521;
    s2 = (s2 + s1) % 65521;
  }
  _addBe32(zlib, ((s2 & 0xFFFF) << 16) | (s1 & 0xFFFF));

  final png = BytesBuilder(copy: false)
    ..add(const <int>[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
  final ihdr = BytesBuilder(copy: false);
  _addBe32(ihdr, width);
  _addBe32(ihdr, height);
  ihdr.add(const <int>[8, 6, 0, 0, 0]);
  _addChunk(png, 'IHDR', ihdr.takeBytes());
  _addChunk(png, 'IDAT', zlib.takeBytes());
  _addChunk(png, 'IEND', Uint8List(0));
  return png.takeBytes();
}

void _addBe32(BytesBuilder out, int v) {
  out
    ..addByte((v >>> 24) & 0xFF)
    ..addByte((v >>> 16) & 0xFF)
    ..addByte((v >>> 8) & 0xFF)
    ..addByte(v & 0xFF);
}

void _addChunk(BytesBuilder out, String type, Uint8List body) {
  _addBe32(out, body.length);
  final chunk = Uint8List(4 + body.length);
  for (var i = 0; i < 4; i++) {
    chunk[i] = type.codeUnitAt(i);
  }
  chunk.setRange(4, chunk.length, body);
  out.add(chunk);
  _addBe32(out, _crc32(chunk));
}

int _crc32(Uint8List bytes) {
  var crc = 0xFFFFFFFF;
  for (var i = 0; i < bytes.length; i++) {
    crc ^= bytes[i];
    for (var bit = 0; bit < 8; bit++) {
      crc = (crc & 1) != 0 ? (crc >>> 1) ^ 0xEDB88320 : (crc >>> 1);
    }
  }
  return (~crc) & 0xFFFFFFFF;
}
