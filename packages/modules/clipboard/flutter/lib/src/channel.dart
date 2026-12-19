/// Flutter [MethodChannel] bridge (`io.github.nativeview.clipboard/flutter`) to the native Darwin
/// Swift and Android Kotlin rich clipboard plugins.
library;

import 'package:flutter/services.dart';
import 'package:nativeview_clipboard_dart/web.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Default Flutter MethodChannel name for the native rich clipboard plugin.
const String nvClipboardFlutterChannelName = 'io.github.nativeview.clipboard/flutter';

/// Exception thrown when the `io.github.nativeview.clipboard/flutter` native plugin is not
/// registered.
///
/// Extends [DirectException] with [ModStatus.unsupported] so callers can handle all channel errors
/// uniformly while adapters can distinguish a missing plugin from an operational `NV_-2` response.
final class ClipboardPluginUnavailableException extends DirectException {
  ClipboardPluginUnavailableException([String message = 'Clipboard Flutter plugin not registered'])
      : super(ModStatus.unsupported.code, message);
}

/// Typed MethodChannel wrapper over `io.github.nativeview.clipboard/flutter` for UTF-8 plain text,
/// HTML, RTF, PNG images, file lists, format presence checks, and clipboard clearing.
final class FlutterRichClipboardChannel {
  const FlutterRichClipboardChannel({
    MethodChannel channel = const MethodChannel(nvClipboardFlutterChannelName),
  }) : _channel = channel;

  final MethodChannel _channel;

  /// Underlying [MethodChannel] (`io.github.nativeview.clipboard/flutter` by default).
  MethodChannel get channel => _channel;

  /// Wire string key representing [format] across Darwin Swift and Android Kotlin plugins.
  static String formatKey(ClipboardFormat format) => switch (format) {
        ClipboardFormat.plainText => 'plainText',
        ClipboardFormat.html => 'html',
        ClipboardFormat.rtf => 'rtf',
        ClipboardFormat.imagePng => 'imagePng',
        ClipboardFormat.fileList => 'fileList',
      };

  /// Maps a Flutter [PlatformException] (`NV_<status>`) back to [DirectException].
  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  /// Maps any channel error to [DirectException], preserving [ClipboardPluginUnavailableException].
  static DirectException mapChannelError(Object error) => switch (error) {
        MissingPluginException(:final message) =>
          ClipboardPluginUnavailableException(message ?? 'Clipboard Flutter plugin not registered'),
        PlatformException() => nvMapPlatformException(error),
        DirectException() => error,
        _ => DirectException(ModStatus.ioError.code, '$error'),
      };

  bool _isUnmockedTestMessenger() {
    var unmockedInTest = false;
    assert(() {
      try {
        final messenger = _channel.binaryMessenger;
        if (messenger.runtimeType.toString() == 'TestDefaultBinaryMessenger') {
          final dynamic testMessenger = messenger;
          unmockedInTest =
              testMessenger.allMessagesHandler == null &&
              testMessenger.checkMockMessageHandler(_channel.name, null) == true;
        }
      } on Object catch (_) {
        unmockedInTest = false;
      }
      return true;
    }());
    return unmockedInTest;
  }

  Future<T> _call<T>(Future<T> Function() op) async {
    if (_isUnmockedTestMessenger()) {
      throw ClipboardPluginUnavailableException('Clipboard Flutter plugin not registered');
    }
    try {
      return await op();
    } on MissingPluginException catch (e) {
      throw ClipboardPluginUnavailableException(e.message ?? 'Clipboard Flutter plugin not registered');
    } on PlatformException catch (e) {
      throw nvMapPlatformException(e);
    }
  }

  /// Reads UTF-8 plain text (`null` when absent).
  Future<String?> readText() => _call(() => _channel.invokeMethod<String>('readText'));

  /// Validates and writes UTF-8 plain text.
  Future<void> writeText(String text) async {
    validateClipboardText(text);
    await _call(() => _channel.invokeMethod<void>('writeText', <String, Object?>{'text': text}));
  }

  /// Queries whether the clipboard currently holds non-empty text.
  Future<bool> hasText() async => (await _call<bool?>(() => _channel.invokeMethod<bool>('hasText'))) ?? false;

  /// Clears the system clipboard.
  Future<void> clear() => _call(() => _channel.invokeMethod<void>('clear'));

  /// Reads multi-format rich text representations (`null` when absent).
  Future<RichClipboardPayload?> readRich() async {
    final raw = await _call(() => _channel.invokeMapMethod<String, Object?>('readRich'));
    if (raw == null) return null;
    final plainText = raw['plainText'];
    final html = raw['html'];
    final rtf = raw['rtf'];
    if ((plainText != null && plainText is! String) ||
        (html != null && html is! String) ||
        (rtf != null && rtf is! String)) {
      throw DirectException(ModStatus.codec.code, 'clipboard readRich returned non-string representation');
    }
    if (plainText == null && html == null && rtf == null) return null;
    return RichClipboardPayload(
      plainText: plainText as String?,
      html: html as String?,
      rtf: rtf as String?,
    );
  }

  /// Validates and writes multi-format rich text representations simultaneously.
  Future<void> writeRich(RichClipboardPayload payload) async {
    validateRichClipboardPayload(payload);
    await _call(
      () => _channel.invokeMethod<void>('writeRich', <String, Object?>{
        'plainText': payload.plainText,
        'html': payload.html,
        'rtf': payload.rtf,
      }),
    );
  }

  /// Reads raw PNG image bytes (`null` when absent), validating the returned PNG header and size cap.
  Future<Uint8List?> readImagePng() async {
    final raw = await _call(() => _channel.invokeMethod<Uint8List>('readImagePng'));
    if (raw == null) return null;
    try {
      validateClipboardPng(raw);
    } on DirectException catch (e) {
      throw DirectException(ModStatus.codec.code, e.message);
    }
    // `MethodChannel.invokeMethod<Uint8List>` already returns a freshly decoded buffer.
    return raw;
  }

  /// Validates and writes raw PNG image bytes.
  Future<void> writeImagePng(Uint8List png) async {
    validateClipboardPng(png);
    await _call(() => _channel.invokeMethod<void>('writeImagePng', <String, Object?>{'png': png}));
  }

  /// Reads copied file paths or URIs (`null` when absent).
  Future<List<String>?> readFiles() async {
    final raw = await _call(() => _channel.invokeListMethod<Object?>('readFiles'));
    if (raw == null || raw.isEmpty) return null;
    if (raw.length > NvClipboardPolicy.clipboardMaxFileListCount) {
      throw DirectException(
        ModStatus.codec.code,
        'clipboard file list exceeded ${NvClipboardPolicy.clipboardMaxFileListCount} entries',
      );
    }
    final out = <String>[];
    for (final item in raw) {
      if (item is! String || item.isEmpty || item.contains('\u0000')) {
        throw DirectException(ModStatus.codec.code, 'clipboard file list contained invalid entry');
      }
      out.add(item);
    }
    return out;
  }

  /// Validates and writes file paths or URIs.
  Future<void> writeFiles(List<String> paths) async {
    validateClipboardFiles(paths);
    await _call(() => _channel.invokeMethod<void>('writeFiles', <String, Object?>{'paths': paths}));
  }

  /// Queries whether the clipboard currently advertises [format].
  Future<bool> hasFormat(ClipboardFormat format) async =>
      (await _call<bool?>(
        () => _channel.invokeMethod<bool>('hasFormat', <String, Object?>{'format': formatKey(format)}),
      )) ??
      false;
}
