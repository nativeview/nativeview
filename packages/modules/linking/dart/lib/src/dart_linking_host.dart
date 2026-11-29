/// Dart Direct-First Hybrid FFI Linking host leaf (`HybridLinkingHost`) with strict RFC 3986
/// scheme validation, cold-start initial URL storage, and `DirectEventHub` `url_received` emission.
library;

import 'dart:collection';
import 'dart:ffi' as ffi;

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

import 'linking_hybrid.generated.dart';

/// Maximum number of queued cold-start / incoming deep-link URLs retained before evicting oldest.
const int maxPendingLinkingUrls = 16;

/// Schemes refused by [validateLinkingUrl] when `denyDangerousSchemes` is enabled.
const Set<String> deniedLinkingSchemes = <String>{
  'file',
  'javascript',
  'vbscript',
  'data',
  'cmd',
  'shell',
  'ms-msdt',
  'search-ms',
  'ms-cxh',
  'mhtml',
  'jscript',
  'wsh',
  'powershell',
};

/// Maximum URL length accepted across Direct-FFI linking calls.
const int maxLinkingUrlLength = 8192;

/// Validates a non-empty RFC 3986-scheme URL with zero ASCII control/whitespace characters.
///
/// Throws [DirectException] (`ModStatus.invalidArg`) on malformed input or (when
/// [denyDangerousSchemes] is `true`) on script/shell/local-file schemes and single-letter drive
/// prefixes such as `C:\...`.
Uri validateLinkingUrl(String raw, {bool denyDangerousSchemes = false}) {
  if (raw.isEmpty || raw.length > maxLinkingUrlLength) {
    throw DirectException(ModStatus.invalidArg.code, 'URL must be non-empty and <= $maxLinkingUrlLength chars');
  }
  for (var i = 0; i < raw.length; i++) {
    final c = raw.codeUnitAt(i);
    if (c <= 0x20 || c == 0x7F) {
      throw DirectException(ModStatus.invalidArg.code, 'URL must not contain spaces or ASCII control characters');
    }
    if (c >= 0xD800 && c <= 0xDBFF) {
      if (i + 1 >= raw.length) {
        throw DirectException(ModStatus.invalidArg.code, 'URL contains unpaired UTF-16 high surrogate');
      }
      final next = raw.codeUnitAt(i + 1);
      if (next < 0xDC00 || next > 0xDFFF) {
        throw DirectException(ModStatus.invalidArg.code, 'URL contains unpaired UTF-16 high surrogate');
      }
      i++;
    } else if (c >= 0xDC00 && c <= 0xDFFF) {
      throw DirectException(ModStatus.invalidArg.code, 'URL contains unpaired UTF-16 low surrogate');
    }
  }
  final colon = raw.indexOf(':');
  if (colon <= 0 || colon + 1 >= raw.length) {
    throw DirectException(ModStatus.invalidArg.code, 'URL must include a non-empty scheme and target');
  }
  final first = raw.codeUnitAt(0);
  final firstAlpha = (first >= 0x41 && first <= 0x5A) || (first >= 0x61 && first <= 0x7A);
  if (!firstAlpha) {
    throw DirectException(ModStatus.invalidArg.code, 'URL scheme must start with an ASCII letter');
  }
  for (var i = 1; i < colon; i++) {
    final c = raw.codeUnitAt(i);
    final ok = (c >= 0x41 && c <= 0x5A) ||
        (c >= 0x61 && c <= 0x7A) ||
        (c >= 0x30 && c <= 0x39) ||
        c == 0x2B ||
        c == 0x2D ||
        c == 0x2E;
    if (!ok) {
      throw DirectException(ModStatus.invalidArg.code, 'URL scheme contains invalid character');
    }
  }
  final uri = Uri.tryParse(raw);
  if (uri == null || uri.scheme.isEmpty) {
    throw DirectException(ModStatus.invalidArg.code, 'unparseable URL');
  }
  final schemeLower = uri.scheme.toLowerCase();
  if ((schemeLower == 'http' || schemeLower == 'https') && (!raw.startsWith('${raw.substring(0, colon)}://') || uri.host.isEmpty)) {
    throw DirectException(ModStatus.invalidArg.code, '$schemeLower URL requires an authority host');
  }
  if (denyDangerousSchemes) {
    if (schemeLower.length < 2 || deniedLinkingSchemes.contains(schemeLower)) {
      throw DirectException(ModStatus.invalidArg.code, 'disallowed URL scheme: $schemeLower');
    }
    if (_hasBackslashBeforeQueryOrFragment(raw, colon)) {
      throw DirectException(ModStatus.invalidArg.code, 'URL path/authority must not contain backslashes');
    }
  }
  return uri;
}

bool _hasBackslashBeforeQueryOrFragment(String raw, int colon) {
  final rest = raw.substring(colon + 1);
  final queryIdx = rest.indexOf('?');
  final fragIdx = rest.indexOf('#');
  final cut = queryIdx < 0
      ? fragIdx
      : fragIdx < 0
          ? queryIdx
          : (queryIdx < fragIdx ? queryIdx : fragIdx);
  final beforeQuery = cut < 0 ? rest : rest.substring(0, cut);
  return beforeQuery.contains('\\');
}

/// Platform URL launcher backend bound by a Dart/Flutter host.
abstract interface class LinkingPlatformAdapter {
  /// Opens a validated external [uri] in the platform's default handler.
  void openUrl(Uri uri);

  /// Reports whether the platform has a registered handler for validated [uri].
  bool canOpenUrl(Uri uri);
}

/// Honest default adapter when no OS URL launcher backend is bound.
final class UnsupportedLinkingAdapter implements LinkingPlatformAdapter {
  const UnsupportedLinkingAdapter();

  @override
  void openUrl(Uri uri) => throw DirectException(
        ModStatus.unsupported.code,
        'no OS URL launcher adapter bound',
      );

  @override
  bool canOpenUrl(Uri uri) => false;
}

/// Dart Direct-FFI [HybridLinkingHost] managing URL validation, cold-start initial URL, and push events.
final class DartLinkingHost extends HybridLinkingHost {
  DartLinkingHost({
    LinkingPlatformAdapter? adapter,
    String? initialUrl,
    this.eventEmitter,
  }) : _adapter = adapter ?? const UnsupportedLinkingAdapter() {
    if (initialUrl != null && initialUrl.isNotEmpty) {
      validateLinkingUrl(initialUrl);
      _initialUrl = initialUrl;
      _enqueuePending(initialUrl);
    }
  }

  LinkingPlatformAdapter _adapter;
  String? _initialUrl;
  final Queue<String> _pendingUrls = Queue<String>();
  NveDirectEventSink? _eventSink;

  void _enqueuePending(String url) {
    if (_pendingUrls.length >= maxPendingLinkingUrls) {
      _pendingUrls.removeFirst();
    }
    _pendingUrls.addLast(url);
  }

  /// Optional test hook intercepting outgoing `url_received` events before native emission.
  int Function(NveSurfaceToken target, String url)? eventEmitter;

  LinkingPlatformAdapter get adapter => _adapter;

  set adapter(LinkingPlatformAdapter value) {
    _adapter = value;
  }

  /// Attaches a `DirectEventHub` push sink (e.g. `api.directEventSink`).
  void attachEventSink(NveDirectEventSink sink) {
    _eventSink = sink;
  }

  /// Detaches the active push sink so later incoming URLs will not call a closed/torn-down sink.
  void detachEventSink() {
    _eventSink = null;
  }

  /// Records the cold-start launch deep-link URL and enqueues it onto the bounded pending FIFO queue.
  void setInitialUrl(String url) {
    validateLinkingUrl(url);
    _initialUrl = url;
    _enqueuePending(url);
  }

  @override
  void openUrl(String url) {
    final uri = validateLinkingUrl(url, denyDangerousSchemes: true);
    _adapter.openUrl(uri);
  }

  @override
  bool canOpenUrl(String url) {
    final uri = validateLinkingUrl(url);
    final scheme = uri.scheme.toLowerCase();
    final colon = url.indexOf(':');
    if (scheme.length < 2 ||
        deniedLinkingSchemes.contains(scheme) ||
        (colon > 0 && _hasBackslashBeforeQueryOrFragment(url, colon))) {
      return false;
    }
    return _adapter.canOpenUrl(uri);
  }

  @override
  String? initialUrl() => _initialUrl;

  @override
  String? takePendingUrl() => _pendingUrls.isEmpty ? null : _pendingUrls.removeFirst();

  /// Enqueues an incoming deep-link URL onto the bounded FIFO queue, latches it as [initialUrl]
  /// if unset, and forwards `url_received` into `DirectEventHub` when a push sink is attached.
  int handleIncomingUrl(String url, {NveSurfaceToken? target}) {
    try {
      validateLinkingUrl(url);
    } on DirectException catch (e) {
      return e.statusCode;
    }
    _initialUrl ??= url;
    _enqueuePending(url);
    final dest = target ?? nveSurfaceToken();
    final hook = eventEmitter;
    if (hook != null) {
      return hook(dest, url);
    }
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) {
      return ModStatus.ok.code;
    }
    return emitLinkingUrlReceived(sink, dest, LinkingUrlReceivedEvent(url: url));
  }

  /// Alias of [handleIncomingUrl] matching Flutter deep-link callback naming (`onUrlOpened`).
  int onUrlOpened(String url, {NveSurfaceToken? target}) => handleIncomingUrl(url, target: target);
}
