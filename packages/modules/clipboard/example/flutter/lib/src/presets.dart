import 'dart:typed_data';

import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';

/// Selectable plain-text preset.
final class TextClipboardPreset {
  const TextClipboardPreset({
    required this.keyName,
    required this.label,
    required this.text,
  });

  final String keyName;
  final String label;
  final String text;
}

/// Selectable rich multi-format clipboard preset.
final class RichClipboardPreset {
  const RichClipboardPreset({
    required this.keyName,
    required this.label,
    required this.payload,
  });

  final String keyName;
  final String label;
  final RichClipboardPayload payload;
}

/// Selectable file-list clipboard preset.
final class FilesClipboardPreset {
  const FilesClipboardPreset({
    required this.keyName,
    required this.label,
    required this.paths,
  });

  final String keyName;
  final String label;
  final List<String> paths;
}

/// Plain-text presets covering emoji, multiline UTF-8, and international diacritics/CJK.
const List<TextClipboardPreset> kTextClipboardPresets = <TextClipboardPreset>[
  TextClipboardPreset(
    keyName: 'preset-text-hello',
    label: 'Hello UTF-8',
    text: 'Hello, Native View! 🚀',
  ),
  TextClipboardPreset(
    keyName: 'preset-text-multiline',
    label: 'Multiline Note',
    text: 'Line 1: Direct-FFI\nLine 2: Clipboard Showcase',
  ),
  TextClipboardPreset(
    keyName: 'preset-text-unicode',
    label: 'Unicode / CJK',
    text: 'Café naïve résumé — 日本語',
  ),
];

/// Rich clipboard presets covering HTML+Plain and HTML+RTF+Plain payloads.
const List<RichClipboardPreset> kRichClipboardPresets = <RichClipboardPreset>[
  RichClipboardPreset(
    keyName: 'preset-rich-html',
    label: 'HTML + Plain',
    payload: RichClipboardPayload(
      plainText: 'NativeView Rich Summary',
      html: '<strong>NativeView</strong> <em>Rich Summary</em>',
      rtf: null,
    ),
  ),
  RichClipboardPreset(
    keyName: 'preset-rich-full',
    label: 'HTML + RTF + Plain',
    payload: RichClipboardPayload(
      plainText: 'Release Notes v0.1',
      html: '<h2>Release Notes v0.1</h2><p>Direct-FFI Clipboard</p>',
      rtf: r'{\rtf1\ansi Release Notes v0.1}',
    ),
  ),
];

/// File-list presets exercising spaces and Unicode paths.
const List<FilesClipboardPreset> kFilesClipboardPresets = <FilesClipboardPreset>[
  FilesClipboardPreset(
    keyName: 'preset-files-docs',
    label: 'Docs & Spaces',
    paths: <String>['/tmp/hello world.txt', '/tmp/caf\u00e9/notes.md'],
  ),
  FilesClipboardPreset(
    keyName: 'preset-files-single',
    label: 'Single File',
    paths: <String>['/tmp/nativeview-export.png'],
  ),
];

/// Display label for each [ClipboardFormat].
String clipboardFormatLabel(ClipboardFormat format) => switch (format) {
      ClipboardFormat.plainText => 'Plain',
      ClipboardFormat.html => 'HTML',
      ClipboardFormat.rtf => 'RTF',
      ClipboardFormat.imagePng => 'PNG',
      ClipboardFormat.fileList => 'Files',
    };

List<int> _pngChunk(String type, List<int> data) {
  final typeBytes = type.codeUnits;
  final out = <int>[
    (data.length >> 24) & 0xFF,
    (data.length >> 16) & 0xFF,
    (data.length >> 8) & 0xFF,
    data.length & 0xFF,
    ...typeBytes,
    ...data,
  ];
  var crc = 0xFFFFFFFF;
  for (final byte in <int>[...typeBytes, ...data]) {
    crc ^= byte;
    for (var i = 0; i < 8; i++) {
      crc = (crc & 1) != 0 ? (crc >>> 1) ^ 0xEDB88320 : (crc >>> 1);
    }
  }
  crc ^= 0xFFFFFFFF;
  out.addAll(<int>[
    (crc >>> 24) & 0xFF,
    (crc >>> 16) & 0xFF,
    (crc >>> 8) & 0xFF,
    crc & 0xFF,
  ]);
  return out;
}

/// Builds a valid 1x1 opaque RGB PNG starting with [NvClipboardPolicy.clipboardPngSignature].
Uint8List makeSamplePngBytes({int r = 0x25, int g = 0x63, int b = 0xEB}) {
  final rawScanline = <int>[0x00, r, g, b];
  var s1 = 1;
  var s2 = 0;
  for (final byte in rawScanline) {
    s1 = (s1 + byte) % 65521;
    s2 = (s2 + s1) % 65521;
  }
  final adler = (s2 << 16) | s1;
  final idatData = <int>[
    0x78, 0x01, 0x01, 0x04, 0x00, 0xFB, 0xFF,
    ...rawScanline,
    (adler >> 24) & 0xFF,
    (adler >> 16) & 0xFF,
    (adler >> 8) & 0xFF,
    adler & 0xFF,
  ];
  const ihdrData = <int>[
    0x00, 0x00, 0x00, 0x01,
    0x00, 0x00, 0x00, 0x01,
    0x08, 0x02, 0x00, 0x00, 0x00,
  ];
  return Uint8List.fromList(<int>[
    ...NvClipboardPolicy.clipboardPngSignature,
    ..._pngChunk('IHDR', ihdrData),
    ..._pngChunk('IDAT', idatData),
    ..._pngChunk('IEND', const <int>[]),
  ]);
}
