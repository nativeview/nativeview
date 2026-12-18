/// Web-safe (zero `dart:ffi`) `nativeview_linking::contract` URL validation, bounded per-surface
/// pending deep-link queue, and platform launcher adapter interface.
library;

import 'dart:convert';

import 'package:nativeview_host/nativeview_host.dart';

import 'linking_hybrid_types.generated.dart';
import 'nv_deep_link_policy.generated.dart';

/// Schemes refused by [validateLinkingUrl] when `denyDangerousSchemes` is enabled.
const Set<String> deniedLinkingSchemes = <String>{
  'file',
  'javascript',
  'vbscript',
  'data',
  'cmd',
  'shell',
  'ms-msdt',
  'search',
  'search-ms',
  'ms-cxh',
  'ms-officecmd',
  'ms-appinstaller',
  'ms-word',
  'ms-excel',
  'ms-powerpoint',
  'ms-access',
  'ms-visio',
  'ms-project',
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

/// Validates a deep link per `nativeview_linking::contract` (trim `SP HT LF FF CR`; 1..=8 KiB of UTF-8;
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
  if (start == end || end - start > NvDeepLinkPolicy.maxUrlBytes) return null;
  var colon = -1;
  for (var i = start; i < end; i++) {
    final b = bytes[i];
    if (b <= 0x20 || b == 0x7F) return null;
    if (colon < 0 && b == 0x3A) colon = i;
  }
  if (colon <= start || colon + 1 >= end || !_isAsciiAlpha(bytes[start])) return null;
  for (var i = start + 1; i < colon; i++) {
    final b = bytes[i];
    if (!(_isAsciiAlpha(b) || (b >= 0x30 && b <= 0x39) || b == 0x2B || b == 0x2D || b == 0x2E)) {
      return null;
    }
  }
  return utf8.decode(bytes.sublist(start, end));
}

Uri _parseOutgoingUri(String url, int colon) {
  final uri = Uri.tryParse(url);
  if (uri == null || uri.scheme.isEmpty) {
    throw DirectException(ModStatus.invalidArg.code, 'unparseable URL');
  }
  final schemeLower = uri.scheme.toLowerCase();
  if ((schemeLower == 'http' || schemeLower == 'https') &&
      (!url.startsWith('${url.substring(0, colon)}://') || uri.host.isEmpty)) {
    throw DirectException(ModStatus.invalidArg.code, '$schemeLower URL requires an authority host');
  }
  return uri;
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
  final uri = _parseOutgoingUri(url, colon);
  final schemeLower = uri.scheme.toLowerCase();
  if (denyDangerousSchemes) {
    if (schemeLower.length < 2 || deniedLinkingSchemes.contains(schemeLower)) {
      throw DirectException(ModStatus.invalidArg.code, 'disallowed URL scheme: $schemeLower');
    }
    if (hasBackslashBeforeQueryOrFragment(url, colon)) {
      throw DirectException(ModStatus.invalidArg.code, 'URL path/authority must not contain backslashes');
    }
  }
  return uri;
}

/// Validates [raw] once for `canOpenUrl`: throws [DirectException] (`ModStatus.invalidArg`) on
/// malformed URLs, returns `null` when the URL uses a denied scheme or contains a backslash
/// before `?`/`#`, and otherwise returns the parsed [Uri] to probe on the platform adapter.
Uri? validateCanOpenLinkingUrl(String raw) {
  final url = contractValidateLinkingUrl(raw);
  if (url == null) throw DirectException(ModStatus.invalidArg.code, 'URL violates the linking contract');
  final colon = url.indexOf(':');
  final uri = _parseOutgoingUri(url, colon);
  final schemeLower = uri.scheme.toLowerCase();
  if (schemeLower.length < 2 ||
      deniedLinkingSchemes.contains(schemeLower) ||
      hasBackslashBeforeQueryOrFragment(url, colon)) {
    return null;
  }
  return uri;
}

/// Returns `true` when [raw] contains a backslash between `:` at [colon] and any `?` or `#`.
bool hasBackslashBeforeQueryOrFragment(String raw, int colon) {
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
    if (_entries.length >= NvDeepLinkPolicy.maxPendingUrls) _entries.removeAt(0);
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

  /// Drains every queued `(targetSurfaceId, url)` entry in FIFO order and empties the queue.
  List<(int, String)> drainAll() {
    if (_entries.isEmpty) return const <(int, String)>[];
    final out = List<(int, String)>.of(_entries);
    _entries.clear();
    return out;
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

/// Web-safe (zero `dart:ffi`) Linking host combining a [LinkingPlatformAdapter], single-source
/// URL validation, and the contract's bounded per-surface deep-link queue.
final class WebLinkingHost {
  WebLinkingHost({LinkingPlatformAdapter adapter = const UnsupportedLinkingAdapter()})
      : _adapter = adapter;

  LinkingPlatformAdapter _adapter;
  final PendingUrlQueue _queue = PendingUrlQueue();

  LinkingPlatformAdapter get adapter => _adapter;

  set adapter(LinkingPlatformAdapter value) {
    _adapter = value;
  }

  /// Number of currently queued deep links across all surfaces.
  int get pendingLength => _queue.length;

  /// Validates [raw] and checks whether the active adapter can open it (returning `false` for
  /// denied dangerous schemes or backslashes before the query/fragment, and throwing
  /// [DirectException] with [ModStatus.invalidArg] for malformed URLs).
  bool canOpenUrl(String raw) {
    final uri = validateCanOpenLinkingUrl(raw);
    return uri != null && _adapter.canOpenUrl(uri);
  }

  /// Validates [raw] (including dangerous-scheme denial) and opens it through [adapter].
  void openUrl(String raw) {
    _adapter.openUrl(validateLinkingUrl(raw, denyDangerousSchemes: true));
  }

  /// Enqueues a cold-start launch deep link for [targetSurfaceId] (`0` = broadcast), idempotent
  /// while the identical entry is still pending.
  bool deliverLaunchUrl(String raw, {int targetSurfaceId = 0}) =>
      _queue.enqueueLaunch(raw, targetSurfaceId);

  /// Enqueues an inbound OS deep link for [targetSurfaceId] (`0` = broadcast).
  bool handleIncomingUrl(String raw, {int targetSurfaceId = 0}) =>
      _queue.enqueue(raw, targetSurfaceId);

  /// Pops the oldest queued deep link matching [surfaceId] or broadcast (`0`).
  String? takePendingUrl(int surfaceId) => _queue.take(surfaceId);

  /// Drops queued entries targeted at [surfaceId] while keeping broadcast entries.
  void discardSurface(int surfaceId) => _queue.discard(surfaceId);

  /// Drains every queued `(targetSurfaceId, url)` entry in FIFO order and clears the queue.
  List<(int, String)> drainAllPending() => _queue.drainAll();
}

/// Opt-in recording adapter for headless tests and standalone examples (never a default fallback).
final class RecordingLinkingAdapter implements LinkingPlatformAdapter {
  RecordingLinkingAdapter({Set<String>? supportedSchemes})
      : supportedSchemes = supportedSchemes ?? <String>{'https', 'http', 'mailto', 'tel', 'nvdemo', 'myapp'};

  final Set<String> supportedSchemes;
  final List<String> openedUrls = <String>[];

  @override
  void openUrl(Uri uri) {
    if (!canOpenUrl(uri)) {
      throw DirectException(ModStatus.unsupported.code, 'no handler for ${uri.scheme}:');
    }
    openedUrls.add(uri.toString());
  }

  @override
  bool canOpenUrl(Uri uri) => supportedSchemes.contains(uri.scheme.toLowerCase());
}

final class _WebLinkingHostLocalProvider implements LinkingLocalProvider {
  _WebLinkingHostLocalProvider(this._host, this._surfaceId);
  final WebLinkingHost _host;
  final int _surfaceId;

  @override
  void openUrl(String url) => _host.openUrl(url);

  @override
  bool canOpenUrl(String url) => _host.canOpenUrl(url);

  @override
  String? takePendingUrl() => _host.takePendingUrl(_surfaceId);

  @override
  bool isAppClip() => false;

  @override
  void presentAppClipOverlay(AppClipOverlayPosition position) {
    throw DirectException(ModStatus.unsupported.code, 'App Clip overlay is only supported on iOS');
  }

  @override
  void dismissAppClipOverlay() {
    throw DirectException(ModStatus.unsupported.code, 'App Clip overlay is only supported on iOS');
  }
}

/// Adapts a pure-Dart/Flutter [WebLinkingHost] into a zero-FFI [LinkingClient].
extension WebLinkingHostClientExt on WebLinkingHost {
  /// Returns an in-process [LinkingClient] backed by this host (web-safe, zero FFI hop).
  LinkingClient toClient({int surfaceId = 0, NvServiceTransport? events}) =>
      LinkingClient.inProcess(_WebLinkingHostLocalProvider(this, surfaceId), events: events);

  /// Registers this host as the default in-process provider for `LinkingClient()`.
  void registerDefault({int surfaceId = 0}) {
    NvServiceRegistry.registerProvider(
      LinkingDirectConstants.serviceId,
      _WebLinkingHostLocalProvider(this, surfaceId),
    );
  }
}
