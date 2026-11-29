/// Dart Direct-First Hybrid FFI Linking host leaf (`HybridLinkingHost`): the
/// `nve_linking::contract` URL validation and pending deep-link queue, plus `url_received` wake-ups.
library;

import 'dart:convert';
import 'dart:ffi' as ffi;

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

import 'linking_hybrid.generated.dart';

/// Maximum number of queued deep links (`nve_linking::contract::MAX_PENDING_URLS`).
const int maxPendingLinkingUrls = 16;

/// Maximum accepted URL length in UTF-8 bytes (`nve_linking::contract::MAX_URL_BYTES`).
const int maxLinkingUrlBytes = 8 * 1024;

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

bool _isTrimByte(int b) => b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0C || b == 0x0D;

bool _isAsciiAlpha(int b) => (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A);

bool _hasLoneSurrogate(String s) {
  for (var i = 0; i < s.length; i++) {
    final c = s.codeUnitAt(i);
    if (c >= 0xD800 && c <= 0xDBFF) {
      if (i + 1 >= s.length) return true;
      final next = s.codeUnitAt(i + 1);
      if (next < 0xDC00 || next > 0xDFFF) return true;
      i++;
    } else if (c >= 0xDC00 && c <= 0xDFFF) {
      return true;
    }
  }
  return false;
}

/// Validates a deep link per `nve_linking::contract` (trim `SP HT LF FF CR`; 1..=8 KiB of UTF-8;
/// no byte <= 0x20 or 0x7F; RFC 3986 scheme; non-empty target), returning the trimmed URL or
/// `null`. Strings with unpaired UTF-16 surrogates (not encodable as UTF-8) are rejected.
String? contractValidateLinkingUrl(String raw) {
  if (_hasLoneSurrogate(raw)) return null;
  final bytes = utf8.encode(raw);
  var start = 0;
  var end = bytes.length;
  while (start < end && _isTrimByte(bytes[start])) {
    start++;
  }
  while (end > start && _isTrimByte(bytes[end - 1])) {
    end--;
  }
  if (start == end || end - start > maxLinkingUrlBytes) return null;
  var colon = -1;
  for (var i = start; i < end; i++) {
    final b = bytes[i];
    if (b <= 0x20 || b == 0x7F) return null;
    if (colon < 0 && b == 0x3A) colon = i;
  }
  if (colon <= start || colon + 1 >= end || !_isAsciiAlpha(bytes[start])) return null;
  for (var i = start + 1; i < colon; i++) {
    final b = bytes[i];
    if (!(_isAsciiAlpha(b) || (b >= 0x30 && b <= 0x39) || b == 0x2B || b == 0x2D || b == 0x2E)) return null;
  }
  return utf8.decode(bytes.sublist(start, end));
}

/// Validates an outgoing URL: the contract, plus a parseable [Uri], an authority for `http(s)`,
/// and (when [denyDangerousSchemes] is `true`) no script/shell/local-file schemes, single-letter
/// drive prefixes such as `C:\...`, or backslashes before the query.
///
/// Throws [DirectException] (`ModStatus.invalidArg`) on malformed or refused input.
Uri validateLinkingUrl(String raw, {bool denyDangerousSchemes = false}) {
  final url = contractValidateLinkingUrl(raw);
  if (url == null) throw DirectException(ModStatus.invalidArg.code, 'URL violates the linking contract');
  final colon = url.indexOf(':');
  final uri = Uri.tryParse(url);
  if (uri == null || uri.scheme.isEmpty) {
    throw DirectException(ModStatus.invalidArg.code, 'unparseable URL');
  }
  final schemeLower = uri.scheme.toLowerCase();
  if ((schemeLower == 'http' || schemeLower == 'https') && (!url.startsWith('${url.substring(0, colon)}://') || uri.host.isEmpty)) {
    throw DirectException(ModStatus.invalidArg.code, '$schemeLower URL requires an authority host');
  }
  if (denyDangerousSchemes) {
    if (schemeLower.length < 2 || deniedLinkingSchemes.contains(schemeLower)) {
      throw DirectException(ModStatus.invalidArg.code, 'disallowed URL scheme: $schemeLower');
    }
    if (_hasBackslashBeforeQueryOrFragment(url, colon)) {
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

/// The contract's bounded FIFO of validated deep links, each addressed to one surface id or
/// broadcast (`0`, claimed by whichever surface drains it first).
final class PendingUrlQueue {
  final List<(int, String)> _entries = <(int, String)>[];

  int get length => _entries.length;

  /// Validates [raw] and appends it for [target], evicting the oldest entry when full.
  bool enqueue(String raw, int target) {
    final url = contractValidateLinkingUrl(raw);
    if (url == null) return false;
    _append(target, url);
    return true;
  }

  /// Launch-URL replay: a no-op while the identical `(target, url)` entry is still pending.
  bool enqueueLaunch(String raw, int target) {
    final url = contractValidateLinkingUrl(raw);
    if (url == null) return false;
    if (!_entries.any((e) => e.$1 == target && e.$2 == url)) _append(target, url);
    return true;
  }

  void _append(int target, String url) {
    if (_entries.length >= maxPendingLinkingUrls) _entries.removeAt(0);
    _entries.add((target, url));
  }

  /// Pops the oldest entry targeted at [surface] or broadcast.
  String? take(int surface) {
    final idx = _entries.indexWhere((e) => e.$1 == 0 || e.$1 == surface);
    return idx < 0 ? null : _entries.removeAt(idx).$2;
  }

  /// Drops every entry targeted at the destroyed [surface] (broadcast entries stay).
  void discard(int surface) {
    if (surface != 0) _entries.removeWhere((e) => e.$1 == surface);
  }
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

/// Dart Direct-FFI [HybridLinkingHost]: outgoing URLs through a [LinkingPlatformAdapter], incoming
/// deep links through the contract [PendingUrlQueue] (queue, then payload-free `url_received`).
final class DartLinkingHost extends HybridLinkingHost {
  DartLinkingHost({LinkingPlatformAdapter? adapter, this.eventEmitter})
      : _adapter = adapter ?? const UnsupportedLinkingAdapter();

  LinkingPlatformAdapter _adapter;
  final PendingUrlQueue _pending = PendingUrlQueue();
  NveDirectEventSink? _eventSink;

  /// Optional test hook intercepting outgoing `url_received` wake-ups before native emission.
  int Function(NveSurfaceToken target)? eventEmitter;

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

  @override
  void openUrl(NveSurfaceToken surface, String url) {
    _adapter.openUrl(validateLinkingUrl(url, denyDangerousSchemes: true));
  }

  @override
  bool canOpenUrl(NveSurfaceToken surface, String url) {
    final uri = validateLinkingUrl(url);
    final scheme = uri.scheme.toLowerCase();
    final trimmed = contractValidateLinkingUrl(url)!;
    final colon = trimmed.indexOf(':');
    if (scheme.length < 2 ||
        deniedLinkingSchemes.contains(scheme) ||
        (colon > 0 && _hasBackslashBeforeQueryOrFragment(trimmed, colon))) {
      return false;
    }
    return _adapter.canOpenUrl(uri);
  }

  @override
  String? takePendingUrl(NveSurfaceToken surface) => _pending.take(surface.surfaceId);

  /// Queues an incoming deep link for [target]'s surface (default: broadcast), then wakes every
  /// surface (routing lives in the queue; a surface without matching entries drains nothing).
  /// Returns `ModStatus.invalidArg` (nothing queued) for a URL the contract rejects.
  int handleIncomingUrl(String url, {NveSurfaceToken? target}) {
    if (!_pending.enqueue(url, target?.surfaceId ?? 0)) return ModStatus.invalidArg.code;
    return _wake();
  }

  /// Replays a launch deep link (e.g. Flutter's cold-start route): queued unless the identical
  /// entry is still undrained, so a re-attached runtime never sees it twice.
  int deliverLaunchUrl(String url, {NveSurfaceToken? target}) {
    if (!_pending.enqueueLaunch(url, target?.surfaceId ?? 0)) return ModStatus.invalidArg.code;
    return _wake();
  }

  /// Drops a destroyed surface's targeted deep links.
  void discardSurface(int surfaceId) => _pending.discard(surfaceId);

  int _wake() {
    final broadcast = nveSurfaceToken();
    final hook = eventEmitter;
    if (hook != null) return hook(broadcast);
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return ModStatus.ok.code;
    return emitLinkingUrlReceived(sink, broadcast, const LinkingUrlReceivedEvent());
  }

  /// Alias of [handleIncomingUrl] matching Flutter deep-link callback naming (`onUrlOpened`).
  int onUrlOpened(String url, {NveSurfaceToken? target}) => handleIncomingUrl(url, target: target);
}
