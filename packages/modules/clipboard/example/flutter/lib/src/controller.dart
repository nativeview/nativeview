import 'package:flutter/foundation.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'presets.dart';

/// Formats [DirectException] and unexpected errors for display in the status banner.
String formatClipboardError(Object error) {
  if (error is DirectException) {
    return 'Error (${error.statusCode}): ${error.message}';
  }
  return error.toString();
}

/// Invalid payload probes demonstrating contract validation and error reporting.
enum ClipboardValidationProbe {
  embeddedNulText('probe-nul-text', 'NUL in Text'),
  emptyRichPayload('probe-empty-rich', 'Empty Rich'),
  badPngSignature('probe-bad-png', 'Bad PNG Signature'),
  oversizedPng('probe-oversized-png', 'Oversized PNG'),
  emptyFileList('probe-empty-files', 'Empty File List'),
  nulFilePath('probe-nul-file', 'NUL in File Path'),
  tooManyFiles('probe-too-many-files', 'Too Many Files');

  const ClipboardValidationProbe(this.keyName, this.label);

  final String keyName;
  final String label;
}

/// Bridges any [ClipboardPlatformAdapter] (including [FlutterClipboardAdapter] and
/// [InMemoryClipboardAdapter]) to the web-safe [ClipboardInProcessHost] consumed by [ClipboardClient].
final class _AdapterInProcessHost implements ClipboardInProcessHost {
  _AdapterInProcessHost(this._adapter);
  final ClipboardPlatformAdapter _adapter;

  @override
  String? readText() => _adapter.readTextSync();
  @override
  void writeText(String text) {
    validateClipboardText(text);
    _adapter.writeTextSync(text);
  }
  @override
  bool hasText() => _adapter.hasTextSync();
  @override
  void clear() => _adapter.clearSync();
  @override
  Future<String?> readTextAsync() => _adapter.readTextAsync();
  @override
  Future<void> writeTextAsync(String text) {
    validateClipboardText(text);
    return _adapter.writeTextAsync(text);
  }
  @override
  RichClipboardPayload? readRich() => _adapter.readRichSync();
  @override
  void writeRich(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _adapter.writeRichSync(payload);
  }
  @override
  bool hasFormat(ClipboardFormat format) => _adapter.hasFormatSync(format);
  @override
  Future<RichClipboardPayload?> readRichAsync() => _adapter.readRichAsync();
  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    return _adapter.writeRichAsync(payload);
  }
  @override
  Uint8List? readImagePng() => _adapter.readImagePngSync();
  @override
  void writeImagePng(Uint8List png) {
    validateClipboardPng(png);
    _adapter.writeImagePngSync(png);
  }
  @override
  Future<Uint8List?> readImagePngAsync() => _adapter.readImagePngAsync();
  @override
  Future<void> writeImagePngAsync(Uint8List png) {
    validateClipboardPng(png);
    return _adapter.writeImagePngAsync(png);
  }
  @override
  List<String>? readFiles() => _adapter.readFilesSync();
  @override
  void writeFiles(List<String> paths) {
    validateClipboardFiles(paths);
    _adapter.writeFilesSync(paths);
  }
  @override
  Future<List<String>?> readFilesAsync() => _adapter.readFilesAsync();
  @override
  Future<void> writeFilesAsync(List<String> paths) {
    validateClipboardFiles(paths);
    return _adapter.writeFilesAsync(paths);
  }
}

/// Testable [ChangeNotifier] driving the Flutter clipboard showcase over [ClipboardClient].
final class ClipboardShowcaseController extends ChangeNotifier {
  ClipboardShowcaseController({
    ClipboardPlatformAdapter? adapter,
  }) : _adapter = adapter ?? FlutterClipboardAdapter() {
    _client = ClipboardClient.inProcess(_AdapterInProcessHost(_adapter));
  }

  final ClipboardPlatformAdapter _adapter;
  late final ClipboardClient _client;

  final Map<ClipboardFormat, bool> _formats = <ClipboardFormat, bool>{
    for (final fmt in ClipboardFormat.values) fmt: false,
  };

  bool _hasText = false;
  String? _lastPlainText;
  RichClipboardPayload? _lastRich;
  Uint8List? _lastPng;
  List<String>? _lastFiles;
  String _lastOperation = 'Ready';
  String? _lastError;
  int _operationCount = 0;
  bool _disposed = false;

  ClipboardPlatformAdapter get adapter => _adapter;
  bool get hasText => _hasText;
  Map<ClipboardFormat, bool> get formats => Map<ClipboardFormat, bool>.unmodifiable(_formats);
  String? get lastPlainText => _lastPlainText;
  RichClipboardPayload? get lastRich => _lastRich;
  Uint8List? get lastPng => _lastPng;
  List<String>? get lastFiles => _lastFiles == null ? null : List<String>.unmodifiable(_lastFiles!);
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;
  int get operationCount => _operationCount;

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  Future<Object?> _refreshFormats() async {
    Object? firstError;
    final adapter = _adapter;
    if (adapter is FlutterClipboardAdapter) {
      try {
        _hasText = await adapter.hasTextAsync();
      } on Object catch (err) {
        _hasText = false;
        firstError ??= err;
      }
      if (_disposed) return firstError;
      for (final fmt in ClipboardFormat.values) {
        try {
          _formats[fmt] = await adapter.hasFormatAsync(fmt);
        } on Object catch (err) {
          _formats[fmt] = false;
          firstError ??= err;
        }
        if (_disposed) return firstError;
      }
      return firstError;
    }

    try {
      _hasText = adapter.hasTextSync();
    } on Object catch (err) {
      _hasText = false;
      firstError ??= err;
    }
    for (final fmt in ClipboardFormat.values) {
      try {
        _formats[fmt] = adapter.hasFormatSync(fmt);
      } on Object catch (err) {
        _formats[fmt] = false;
        firstError ??= err;
      }
    }
    return firstError;
  }

  /// Refreshes format presence flags via async OS channel probes on [FlutterClipboardAdapter]
  /// (or synchronous probes on in-memory adapters), surfacing unsupported/channel errors.
  Future<void> probeFormats() async {
    final probeErr = await _refreshFormats();
    if (_disposed) return;
    _operationCount += 1;
    if (probeErr != null) {
      _lastOperation = 'Probed Formats (Unsupported)';
      _lastError = formatClipboardError(probeErr);
    } else {
      _lastOperation = 'Probed Formats';
      _lastError = null;
    }
    _notify();
  }

  /// Writes plain text after validating against [validateClipboardText].
  Future<void> writeText(String text) async {
    try {
      await _client.writeTextAsync(text);
      if (_disposed) return;
      _lastPlainText = text;
      _lastRich = null;
      _lastPng = null;
      _lastFiles = null;
      _lastOperation = 'Wrote Plain Text (${text.length} chars)';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Write Plain Text Rejected';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Reads plain text from the active adapter.
  Future<void> readText() async {
    try {
      final text = await _client.readTextAsync();
      if (_disposed) return;
      _lastPlainText = text;
      _lastOperation = text == null ? 'Read Plain Text (empty)' : 'Read Plain Text';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Read Plain Text Failed';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Writes a multi-format [RichClipboardPayload] after [validateRichClipboardPayload].
  Future<void> writeRich(RichClipboardPayload payload) async {
    try {
      await _client.writeRichAsync(payload);
      if (_disposed) return;
      _lastRich = payload;
      _lastPlainText = payload.plainText;
      _lastPng = null;
      _lastFiles = null;
      _lastOperation = 'Wrote Rich Payload';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Write Rich Payload Rejected';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Reads a multi-format [RichClipboardPayload] from the active adapter.
  Future<void> readRich() async {
    try {
      final payload = await _client.readRichAsync();
      if (_disposed) return;
      _lastRich = payload;
      _lastPlainText = payload?.plainText;
      _lastOperation = payload == null ? 'Read Rich Payload (empty)' : 'Read Rich Payload';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Read Rich Payload Failed';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Writes the sample 1x1 PNG validated against [validateClipboardPng].
  Future<void> writeSamplePng() => writePng(makeSamplePngBytes());

  /// Writes raw PNG bytes validated against [validateClipboardPng].
  Future<void> writePng(Uint8List png) async {
    try {
      await _client.writeImagePngAsync(png);
      if (_disposed) return;
      _lastPng = Uint8List.fromList(png);
      _lastPlainText = null;
      _lastRich = null;
      _lastFiles = null;
      _lastOperation = 'Wrote PNG (${png.length} B)';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Write PNG Rejected';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Reads raw PNG bytes from the active adapter.
  Future<void> readPng() async {
    try {
      final png = await _client.readImagePngAsync();
      if (_disposed) return;
      _lastPng = png;
      _lastOperation = png == null ? 'Read PNG (empty)' : 'Read PNG (${png.length} B)';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Read PNG Failed';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Writes a list of file paths validated against [validateClipboardFiles].
  Future<void> writeFiles(List<String> paths) async {
    try {
      await _client.writeFilesAsync(paths);
      if (_disposed) return;
      _lastFiles = List<String>.of(paths);
      _lastPlainText = null;
      _lastRich = null;
      _lastPng = null;
      _lastOperation = 'Wrote ${paths.length} File Path(s)';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Write Files Rejected';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Reads copied file paths from the active adapter.
  Future<void> readFiles() async {
    try {
      final files = await _client.readFilesAsync();
      if (_disposed) return;
      _lastFiles = files;
      _lastOperation = files == null ? 'Read Files (empty)' : 'Read ${files.length} File Path(s)';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Read Files Failed';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Clears clipboard contents and refreshes format flags.
  Future<void> clear() async {
    try {
      final adapter = _adapter;
      if (adapter is FlutterClipboardAdapter) {
        await adapter.clearAsync();
      } else {
        _client.clear();
      }
      if (_disposed) return;
      _lastPlainText = null;
      _lastRich = null;
      _lastPng = null;
      _lastFiles = null;
      _lastOperation = 'Cleared Clipboard';
      _lastError = null;
      _operationCount += 1;
      await _refreshFormats();
      if (_disposed) return;
    } on Object catch (err) {
      if (_disposed) return;
      _lastOperation = 'Clear Failed';
      _lastError = formatClipboardError(err);
    }
    _notify();
  }

  /// Executes a contract validation probe exercising [NvClipboardPolicy] checks.
  Future<void> runValidationProbe(ClipboardValidationProbe probe) {
    switch (probe) {
      case ClipboardValidationProbe.embeddedNulText:
        return writeText('hello\u0000world');
      case ClipboardValidationProbe.emptyRichPayload:
        return writeRich(const RichClipboardPayload(plainText: null, html: null, rtf: null));
      case ClipboardValidationProbe.badPngSignature:
        return writePng(Uint8List.fromList(const <int>[0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x00, 0x00]));
      case ClipboardValidationProbe.oversizedPng:
        final bytes = Uint8List(NvClipboardPolicy.clipboardMaxImagePngBytes + 1);
        bytes.setRange(
          0,
          NvClipboardPolicy.clipboardPngSignature.length,
          NvClipboardPolicy.clipboardPngSignature,
        );
        return writePng(bytes);
      case ClipboardValidationProbe.emptyFileList:
        return writeFiles(const <String>[]);
      case ClipboardValidationProbe.nulFilePath:
        return writeFiles(const <String>['/tmp/bad\u0000path.txt']);
      case ClipboardValidationProbe.tooManyFiles:
        final overCap = List<String>.generate(
          NvClipboardPolicy.clipboardMaxFileListCount + 1,
          (i) => '/tmp/file-$i.txt',
        );
        return writeFiles(overCap);
    }
  }

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}
