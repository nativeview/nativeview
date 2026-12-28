/// Web-safe share payload validation and platform adapter contracts (zero `dart:ffi`).
library;

import 'dart:async';
import 'dart:convert' show utf8;

import 'package:nativeview_host/nativeview_host.dart'
    show DirectException, ModStatus, NvCancelToken, NvServiceRegistry;

import 'nv_share_policy.generated.dart';
import 'share_hybrid_types.generated.dart';

bool _isUnicodeDisallowed(int cp) =>
    (cp >= 0x0080 && cp <= 0x009F) ||
    cp == 0x061C ||
    (cp >= 0x200E && cp <= 0x200F) ||
    (cp >= 0x2028 && cp <= 0x202E) ||
    (cp >= 0x2066 && cp <= 0x2069);

bool _isWhitespace(int cp) =>
    cp == 0x0020 ||
    (cp >= 0x0009 && cp <= 0x000D) ||
    cp == 0x0085 ||
    cp == 0x00A0 ||
    cp == 0x1680 ||
    (cp >= 0x2000 && cp <= 0x200A) ||
    cp == 0x2028 ||
    cp == 0x2029 ||
    cp == 0x202F ||
    cp == 0x205F ||
    cp == 0x3000;

bool _hasVisibleContent(String value) {
  for (final cp in value.runes) {
    if (cp <= 0x001F || cp == 0x007F || _isUnicodeDisallowed(cp) || _isWhitespace(cp)) {
      continue;
    }
    return true;
  }
  return false;
}

void _validateChars(String value, int maxBytes, String fieldName, {bool multiline = false}) {
  if (utf8.encode(value).length > maxBytes) {
    throw DirectException(ModStatus.invalidArg.code, 'share $fieldName exceeds $maxBytes bytes');
  }
  for (final cp in value.runes) {
    final ctrl = cp < 0x0020 && (!multiline || (cp != 0x0A && cp != 0x0D && cp != 0x09));
    if (ctrl || cp == 0x007F || _isUnicodeDisallowed(cp)) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'share $fieldName contains disallowed control characters',
      );
    }
  }
}

final RegExp _invalidFileName = RegExp(
  r'[<>:"/\\|?*]|[. ]$|^(con|prn|aux|nul|(com|lpt)[0-9\u00b9\u00b2\u00b3])( *\.|$)',
  caseSensitive: false,
);
final RegExp _validMimeType = RegExp(
  r'^[a-zA-Z0-9!#$&^_.+-]{1,127}/[a-zA-Z0-9!#$&^_.+-]{1,127}$',
);

/// Validates a share URL (`http://`, `https://`, or `mailto:` only, up to [NvSharePolicy.maxShareUrlBytes]).
void validateShareUrl(String url) {
  if (url.isEmpty || utf8.encode(url).length > NvSharePolicy.maxShareUrlBytes) {
    throw DirectException(ModStatus.invalidArg.code, 'invalid share url length');
  }
  for (final cp in url.runes) {
    if (cp <= 0x0020 || cp == 0x007F || _isUnicodeDisallowed(cp) || _isWhitespace(cp)) {
      throw DirectException(ModStatus.invalidArg.code, 'share url contains disallowed characters');
    }
  }
  final lower = url.toLowerCase();
  final validPrefix = (lower.startsWith('https://') &&
          url.length > 8 &&
          !const <String>['/', '?', '#'].contains(url[8])) ||
      (lower.startsWith('http://') &&
          url.length > 7 &&
          !const <String>['/', '?', '#'].contains(url[7])) ||
      (lower.startsWith('mailto:') && url.length > 7);
  if (!validPrefix) {
    throw DirectException(ModStatus.invalidArg.code, 'share url scheme must be http, https, or mailto');
  }
}

/// Validates a single share file path entry against [NvSharePolicy].
void validateShareFilePath(String path) {
  if (path.isEmpty || !_hasVisibleContent(path)) {
    throw DirectException(ModStatus.invalidArg.code, 'share file path must not be empty');
  }
  _validateChars(path, NvSharePolicy.maxShareFilePathBytes, 'filePath');
}

/// Validates an optional share activity identifier against [NvSharePolicy].
void validateShareActivityType(String? activityType) {
  if (activityType == null || activityType.isEmpty) return;
  _validateChars(activityType, NvSharePolicy.maxShareActivityTypeBytes, 'activityType');
}

/// Validates [payload] strictly against [NvSharePolicy] and shared contract rules.
void validateSharePayload(SharePayload payload) {
  if (payload.title case final title?) {
    _validateChars(title, NvSharePolicy.maxShareTitleBytes, 'title');
  }
  if (payload.subject case final subject?) {
    _validateChars(subject, NvSharePolicy.maxShareSubjectBytes, 'subject');
  }
  var hasText = false;
  if (payload.text case final text?) {
    _validateChars(text, NvSharePolicy.maxShareTextBytes, 'text', multiline: true);
    hasText = _hasVisibleContent(text);
  }
  var hasUrl = false;
  if (payload.url case final url?) {
    validateShareUrl(url);
    hasUrl = true;
  }
  final file = payload.attachment;
  if (file != null) {
    _validateChars(file.name, NvSharePolicy.maxShareFileNameBytes, 'filename');
    if (!_hasVisibleContent(file.name) ||
        _invalidFileName.hasMatch(file.name) ||
        !_validMimeType.hasMatch(file.mimeType)) {
      throw DirectException(ModStatus.invalidArg.code, 'invalid share attachment');
    }
  }
  if (payload.filePaths.length + (file == null ? 0 : 1) > NvSharePolicy.maxShareFilePaths) {
    throw DirectException(ModStatus.invalidArg.code, 'too many share file paths');
  }
  for (final fp in payload.filePaths) {
    validateShareFilePath(fp);
  }
  if (!hasText && !hasUrl && payload.filePaths.isEmpty && file == null) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'share payload must contain non-empty text, url, or filePaths',
    );
  }
}

/// Platform-neutral adapter implemented by Flutter plugins, Web, and in-memory test harnesses.
abstract interface class SharePlatformAdapter {
  bool canShareSync();
  Future<ShareResult> shareAsync(SharePayload payload);
}

/// Default fallback adapter reporting share unavailable.
final class UnsupportedShareAdapter implements SharePlatformAdapter {
  const UnsupportedShareAdapter();

  @override
  bool canShareSync() => false;

  @override
  Future<ShareResult> shareAsync(SharePayload payload) {
    validateSharePayload(payload);
    return Future<ShareResult>.error(
      DirectException(ModStatus.unsupported.code, 'native share sheet is unsupported'),
    );
  }
}

/// Deterministic in-memory [SharePlatformAdapter] for tests and headless runs.
final class InMemoryShareAdapter implements SharePlatformAdapter {
  InMemoryShareAdapter({
    this.canShare = true,
    ShareResult? nextResult,
    this.asyncShareHook,
  }) : nextResult = nextResult ??
            const ShareResult(outcome: ShareOutcome.completed, activityType: 'memory.share');

  bool canShare;
  ShareResult nextResult;
  Future<ShareResult> Function(SharePayload payload)? asyncShareHook;
  final List<SharePayload> sharedPayloads = <SharePayload>[];

  @override
  bool canShareSync() => canShare;

  @override
  Future<ShareResult> shareAsync(SharePayload payload) async {
    validateSharePayload(payload);
    if (!canShare) {
      throw DirectException(ModStatus.unsupported.code, 'share disabled in memory adapter');
    }
    sharedPayloads.add(payload);
    final hook = asyncShareHook;
    if (hook != null) {
      return hook(payload);
    }
    return nextResult;
  }
}

final class _AdapterLocalProvider implements ShareLocalProvider {
  _AdapterLocalProvider(this._adapter);
  final SharePlatformAdapter _adapter;

  @override
  bool canShare() => _adapter.canShareSync();

  @override
  Future<ShareResult> share(SharePayload payload, {NvCancelToken? cancelToken}) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<ShareResult>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    validateSharePayload(payload);
    final completer = Completer<ShareResult>();
    final unreg = cancelToken?.onCancel(() {
      if (!completer.isCompleted) {
        completer.completeError(DirectException(ModStatus.cancelled.code, 'cancelled'));
      }
    });
    _adapter.shareAsync(payload).then(
      (res) {
        unreg?.call();
        if (!completer.isCompleted) completer.complete(res);
      },
      onError: (Object err, StackTrace st) {
        unreg?.call();
        if (!completer.isCompleted) completer.completeError(err, st);
      },
    );
    return completer.future;
  }
}

/// Adapts any pure-Dart/Flutter [SharePlatformAdapter] into a zero-FFI [ShareClient].
extension SharePlatformAdapterClientExt on SharePlatformAdapter {
  /// Wraps this adapter as a [ShareLocalProvider] for `NvServiceRegistry` / in-process clients.
  ShareLocalProvider toLocalProvider() => _AdapterLocalProvider(this);

  /// Returns an in-process [ShareClient] backed by this adapter (web-safe, zero FFI hop).
  ShareClient toClient() => ShareClient.inProcess(_AdapterLocalProvider(this));

  /// Registers this adapter as the default in-process provider for `ShareClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(ShareDirectConstants.serviceId, _AdapterLocalProvider(this));
  }
}
