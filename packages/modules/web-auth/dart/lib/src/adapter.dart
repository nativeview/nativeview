/// Web-safe (zero `dart:ffi`) WebAuth platform adapter, policy validation, and deterministic
/// in-memory adapter.
library;

import 'dart:async';
import 'dart:convert';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_web_auth_policy.generated.dart';
import 'web_auth_hybrid_types.generated.dart';

/// Platform web-auth backend bound by a Dart/Flutter host.
abstract interface class WebAuthPlatformAdapter {
  /// Reports whether interactive browser authentication is available.
  bool canAuthenticateSync();

  /// Presents an interactive web-auth flow and resolves with the outcome and callback URL.
  Future<WebAuthResult> authenticateAsync(WebAuthRequest request);

  /// Cancels the currently active authentication session, if any.
  void cancelSessionSync();
}

const Set<String> _disallowedSchemes = <String>{
  'javascript',
  'data',
  'file',
  'about',
  'vbscript',
  'blob',
  'filesystem',
};

bool _hasDisallowedUrlChars(String value) {
  for (final cp in value.runes) {
    if (cp <= 0x20 ||
        cp == 0x22 ||
        cp == 0x3C ||
        cp == 0x3E ||
        cp == 0x5C ||
        cp == 0x60 ||
        cp == 0x7B ||
        cp == 0x7C ||
        cp == 0x7D ||
        cp == 0x5E ||
        (cp >= 0x7F && cp <= 0x9F) ||
        cp == 0x061C ||
        cp == 0x00A0 ||
        cp == 0x1680 ||
        (cp >= 0x2000 && cp <= 0x200F) ||
        (cp >= 0x2028 && cp <= 0x202F) ||
        cp == 0x205F ||
        (cp >= 0x2066 && cp <= 0x2069) ||
        cp == 0x3000) {
      return true;
    }
  }
  return false;
}

bool _isValidPort(String port) {
  if (port.isEmpty || port.length > 5) return false;
  var val = 0;
  for (var i = 0; i < port.length; i++) {
    final code = port.codeUnitAt(i);
    if (code < 0x30 || code > 0x39) return false;
    val = val * 10 + (code - 0x30);
  }
  return val <= 65535;
}

/// Validates an authorization URL (`https://` or RFC 8252 loopback `http://`) against
/// [NvWebAuthPolicy].
void validateWebAuthUrl(String url) {
  const maxBytes = NvWebAuthPolicy.maxWebAuthUrlBytes;
  if (url.isEmpty || utf8.encode(url).length > maxBytes || _hasDisallowedUrlChars(url)) {
    throw DirectException(ModStatus.invalidArg.code, 'invalid web-auth URL');
  }
  final sep = url.indexOf('://');
  if (sep <= 0) {
    throw DirectException(ModStatus.invalidArg.code, 'web-auth URL missing scheme');
  }
  final scheme = url.substring(0, sep).toLowerCase();
  if (scheme != 'https' && scheme != 'http') {
    throw DirectException(ModStatus.invalidArg.code, 'unsupported web-auth URL scheme: $scheme');
  }

  final rest = url.substring(sep + 3);
  var authEnd = rest.length;
  for (var i = 0; i < rest.length; i++) {
    final c = rest.codeUnitAt(i);
    if (c == 0x2F || c == 0x3F || c == 0x23) {
      authEnd = i;
      break;
    }
  }
  if (authEnd == 0) {
    throw DirectException(ModStatus.invalidArg.code, 'web-auth URL missing host');
  }
  final authority = rest.substring(0, authEnd);
  if (authority.contains('@')) {
    throw DirectException(ModStatus.invalidArg.code, 'web-auth URL must not include userinfo');
  }

  final String host;
  if (authority.startsWith('[')) {
    final close = authority.indexOf(']');
    if (close < 0) {
      throw DirectException(ModStatus.invalidArg.code, 'malformed IPv6 host in web-auth URL');
    }
    host = authority.substring(0, close + 1);
    if (close + 1 < authority.length) {
      if (authority.codeUnitAt(close + 1) != 0x3A ||
          !_isValidPort(authority.substring(close + 2))) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid port in web-auth URL');
      }
    }
  } else {
    final colon = authority.indexOf(':');
    if (colon >= 0) {
      host = authority.substring(0, colon);
      if (!_isValidPort(authority.substring(colon + 1))) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid port in web-auth URL');
      }
    } else {
      host = authority;
    }
  }
  if (host.isEmpty) {
    throw DirectException(ModStatus.invalidArg.code, 'web-auth URL missing host');
  }
  if (scheme == 'https') {
    if (RegExp(r'^\.+$').hasMatch(host)) {
      throw DirectException(ModStatus.invalidArg.code, 'invalid host in web-auth URL');
    }
    return;
  }
  final lowerHost = host.toLowerCase();
  if (lowerHost != '127.0.0.1' && lowerHost != '[::1]' && lowerHost != 'localhost') {
    throw DirectException(
      ModStatus.invalidArg.code,
      'plain http:// web-auth URLs are restricted to loopback hosts',
    );
  }
}

/// Validates an RFC 3986 callback URI scheme against [NvWebAuthPolicy].
void validateWebAuthCallbackScheme(String scheme) {
  const maxBytes = NvWebAuthPolicy.maxWebAuthCallbackSchemeBytes;
  if (scheme.isEmpty ||
      scheme.length > maxBytes ||
      !RegExp(r'^[A-Za-z][A-Za-z0-9+.-]*$').hasMatch(scheme) ||
      _disallowedSchemes.contains(scheme.toLowerCase())) {
    throw DirectException(ModStatus.invalidArg.code, 'invalid web-auth callback scheme');
  }
}

/// Validates a returned callback URL against [expectedScheme] and
/// [NvWebAuthPolicy.maxWebAuthCallbackUrlBytes].
void validateWebAuthCallbackUrl(String callbackUrl, String expectedScheme) {
  validateWebAuthCallbackScheme(expectedScheme);
  const maxBytes = NvWebAuthPolicy.maxWebAuthCallbackUrlBytes;
  if (callbackUrl.isEmpty ||
      utf8.encode(callbackUrl).length > maxBytes ||
      _hasDisallowedUrlChars(callbackUrl)) {
    throw DirectException(ModStatus.invalidArg.code, 'invalid web-auth callback URL');
  }
  final colon = callbackUrl.indexOf(':');
  if (colon <= 0) {
    throw DirectException(ModStatus.invalidArg.code, 'web-auth callback URL missing scheme');
  }
  final actualScheme = callbackUrl.substring(0, colon).toLowerCase();
  if (_disallowedSchemes.contains(actualScheme) ||
      actualScheme != expectedScheme.toLowerCase()) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'web-auth callback URL scheme mismatch: $actualScheme',
    );
  }
}

/// Validates a complete [WebAuthRequest].
void validateWebAuthRequest(WebAuthRequest request) {
  validateWebAuthUrl(request.url);
  validateWebAuthCallbackScheme(request.callbackScheme);
}

/// Honest default adapter when no OS/Flutter web-auth backend is bound.
final class UnsupportedWebAuthAdapter implements WebAuthPlatformAdapter {
  const UnsupportedWebAuthAdapter();

  @override
  bool canAuthenticateSync() => false;

  @override
  Future<WebAuthResult> authenticateAsync(WebAuthRequest request) {
    validateWebAuthRequest(request);
    return Future<WebAuthResult>.error(
      DirectException(ModStatus.unsupported.code, 'no OS web-auth adapter bound'),
    );
  }

  @override
  void cancelSessionSync() {}
}

/// Deterministic opt-in in-memory [WebAuthPlatformAdapter] for tests and headless runs.
final class InMemoryWebAuthAdapter implements WebAuthPlatformAdapter {
  InMemoryWebAuthAdapter({
    this.canAuthenticate = true,
    this.deferred = false,
    this.immediateCallbackUrl,
  });

  bool canAuthenticate;
  bool deferred;
  String? immediateCallbackUrl;

  final List<WebAuthRequest> _requests = <WebAuthRequest>[];
  Completer<WebAuthResult>? _pending;
  WebAuthRequest? _activeRequest;
  int _cancelCount = 0;

  List<WebAuthRequest> get recordedRequests => List<WebAuthRequest>.unmodifiable(_requests);
  bool get hasActiveSession => _pending != null;
  int get cancelSessionCount => _cancelCount;

  /// Completes a deferred in-flight session with [callbackUrl].
  void completePending(String callbackUrl) {
    final pending = _pending;
    final req = _activeRequest;
    if (pending == null || req == null) {
      throw DirectException(ModStatus.notFound.code, 'no active web-auth session');
    }
    validateWebAuthCallbackUrl(callbackUrl, req.callbackScheme);
    _pending = null;
    _activeRequest = null;
    if (!pending.isCompleted) {
      pending.complete(WebAuthResult(outcome: WebAuthOutcome.completed, callbackUrl: callbackUrl));
    }
  }

  @override
  bool canAuthenticateSync() => canAuthenticate;

  @override
  Future<WebAuthResult> authenticateAsync(WebAuthRequest request) {
    validateWebAuthRequest(request);
    if (!canAuthenticate) {
      return Future<WebAuthResult>.error(
        DirectException(ModStatus.unsupported.code, 'web-auth unavailable'),
      );
    }
    if (_pending != null) {
      return Future<WebAuthResult>.error(
        DirectException(ModStatus.invalidArg.code, 'another web-auth session is already active'),
      );
    }
    _requests.add(request);
    if (deferred) {
      final completer = Completer<WebAuthResult>();
      _pending = completer;
      _activeRequest = request;
      return completer.future;
    }
    final cb = immediateCallbackUrl ??
        (request.callbackScheme.toLowerCase() == 'http'
            ? 'http://127.0.0.1:0/callback?code=dart-demo-code&state=dart-demo-state'
            : '${request.callbackScheme}://callback?code=dart-demo-code&state=dart-demo-state');
    return Future<WebAuthResult>.value(
      WebAuthResult(outcome: WebAuthOutcome.completed, callbackUrl: cb),
    );
  }

  @override
  void cancelSessionSync() {
    _cancelCount += 1;
    final pending = _pending;
    _pending = null;
    _activeRequest = null;
    if (pending != null && !pending.isCompleted) {
      pending.complete(WebAuthResult(outcome: WebAuthOutcome.cancelled, callbackUrl: null));
    }
  }
}

final class _AdapterLocalProvider implements WebAuthLocalProvider {
  _AdapterLocalProvider(this._adapter);
  final WebAuthPlatformAdapter _adapter;

  @override
  bool canAuthenticate() => _adapter.canAuthenticateSync();

  @override
  Future<WebAuthResult> authenticate(WebAuthRequest request, {NvCancelToken? cancelToken}) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<WebAuthResult>.error(
        DirectException(ModStatus.cancelled.code, 'web-auth request cancelled'),
      );
    }
    try {
      validateWebAuthRequest(request);
    } on Object catch (err, st) {
      return Future<WebAuthResult>.error(err, st);
    }
    final completer = Completer<WebAuthResult>();
    void Function()? detach;
    detach = cancelToken?.onCancel(() {
      _adapter.cancelSessionSync();
      if (!completer.isCompleted) {
        completer.completeError(
          DirectException(ModStatus.cancelled.code, 'web-auth request cancelled'),
        );
      }
    });
    unawaited(
      _adapter.authenticateAsync(request).then(
        (res) {
          detach?.call();
          if (!completer.isCompleted) completer.complete(res);
        },
        onError: (Object err, StackTrace st) {
          detach?.call();
          if (!completer.isCompleted) completer.completeError(err, st);
        },
      ),
    );
    return completer.future;
  }

  @override
  void cancelSession() => _adapter.cancelSessionSync();
}

/// Adapts any pure-Dart/Flutter [WebAuthPlatformAdapter] into a zero-FFI [WebAuthClient].
extension WebAuthPlatformAdapterClientExt on WebAuthPlatformAdapter {
  /// Wraps this adapter as a [WebAuthLocalProvider] for `NvServiceRegistry` / in-process clients.
  WebAuthLocalProvider toLocalProvider() => _AdapterLocalProvider(this);

  /// Returns an in-process [WebAuthClient] backed by this adapter (web-safe, zero FFI hop).
  WebAuthClient toClient() => WebAuthClient.inProcess(_AdapterLocalProvider(this));

  /// Registers this adapter as the default in-process provider for `WebAuthClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(
      WebAuthDirectConstants.serviceId,
      _AdapterLocalProvider(this),
    );
  }
}
