/// Web-safe (zero `dart:ffi`, zero `dart:io`) Filesystem delegate contracts and path helpers.
library;

import 'dart:async';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'filesystem_hybrid_types.generated.dart';

/// Optional platform override resolving well-known directories (e.g. mobile sandbox paths).
typedef StandardPathResolver = String? Function(StandardPathKind kind);

/// Pluggable non-blocking file & directory picker delegate for `DartFilesystemHost`.
///
/// Return `null` when the user dismisses the dialog: per `filesystem.nv.rs`, `DartFilesystemHost`
/// resolves user-dismissed `pickFiles` to `const <String>[]` (`Ok(vec![])`) and user-dismissed
/// `saveFile` to `null` (`Ok(None)` / `ModStatus.okNone`), reserving `ModStatus.cancelled` (`-6`)
/// strictly for programmatic `cancel(requestId)` / pre-cancel tombstones.
abstract interface class FilePickerDelegate {
  /// Opens a file or directory picker dialog. Returns `null` when cancelled by the user.
  Future<List<String>?> pickFiles(FilePickerOptions options, {int requestId = 0});

  /// Opens a save-file dialog. Returns `null` when cancelled by the user.
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0});

  /// Best-effort cancellation hook for an active dialog started with [requestId].
  void cancel(int requestId);
}

/// Strips redundant trailing path separators while preserving filesystem roots (`/` or `C:\`).
String normalizeDirectoryPath(String rawPath) {
  var out = rawPath.trim();
  while (out.length > 1) {
    final last = out.codeUnitAt(out.length - 1);
    if (last != 0x2F && last != 0x5C) {
      break;
    }
    if (out.length == 3 && out.codeUnitAt(1) == 0x3A) {
      // Preserve Windows drive roots such as `C:\`.
      break;
    }
    out = out.substring(0, out.length - 1);
  }
  return out;
}

String _trimAsciiSpaceAndTab(String raw) {
  var start = 0;
  var end = raw.length;
  while (start < end) {
    final code = raw.codeUnitAt(start);
    if (code != 0x20 && code != 0x09) {
      break;
    }
    start += 1;
  }
  while (end > start) {
    final code = raw.codeUnitAt(end - 1);
    if (code != 0x20 && code != 0x09) {
      break;
    }
    end -= 1;
  }
  return raw.substring(start, end);
}

/// Returns `true` if [raw] (after trimming ASCII spaces and tabs) is `*` or `*.*`,
/// matching `nv_fs_c_is_wildcard_ext` in `helpers_c.h`.
bool isWildcardExtension(String raw) {
  final trimmed = _trimAsciiSpaceAndTab(raw);
  return trimmed == '*' || trimmed == '*.*';
}

/// Normalizes a file extension (`*.png`, `.md`, `txt`) matching `nv_fs_c_sanitize_extension`
/// in `helpers_c.h`.
///
/// Trims only ASCII space (`' '`) and tab (`'\t'`) and rejects empty results, control characters
/// (`<= 0x20` or `0x7F`), path separators, and glob/delimiter characters (`;`, `:`, `*`, `?`).
String? sanitizeFilterExtension(String raw) {
  var s = _trimAsciiSpaceAndTab(raw);
  if (s.isEmpty) {
    return null;
  }
  if (s.startsWith('*.')) {
    s = s.substring(2);
  }
  while (s.startsWith('.')) {
    s = s.substring(1);
  }
  if (s.isEmpty) {
    return null;
  }
  for (var i = 0; i < s.length; i++) {
    final code = s.codeUnitAt(i);
    if (code <= 0x20 ||
        code == 0x7F ||
        code == 0x2F || // '/'
        code == 0x5C || // '\'
        code == 0x3B || // ';'
        code == 0x3A || // ':'
        code == 0x2A || // '*'
        code == 0x3F) {
      return null;
    }
  }
  return s;
}

/// Deterministic in-memory [FilesystemLocalProvider] for pure-Dart tests and headless apps.
final class InMemoryFilesystemLocalProvider implements FilesystemLocalProvider {
  InMemoryFilesystemLocalProvider({
    Map<StandardPathKind, String>? paths,
    this.pickerDelegate,
  }) : _paths = <StandardPathKind, String>{
          StandardPathKind.data: '/mem/data',
          StandardPathKind.cache: '/mem/cache',
          StandardPathKind.config: '/mem/config',
          StandardPathKind.temp: '/mem/tmp',
          StandardPathKind.documents: '/mem/documents',
          StandardPathKind.downloads: '/mem/downloads',
          ...?paths,
        };

  final Map<StandardPathKind, String> _paths;
  final Map<String, Uint8List> _files = <String, Uint8List>{};
  final Map<String, (String, AccessMode, GrantState)> _grants =
      <String, (String, AccessMode, GrantState)>{};
  FilePickerDelegate? pickerDelegate;
  int _nextReqId = 1;
  int _nextGrantId = 1;

  static void _requireNonEmpty(String value) {
    if (value.isEmpty || value.contains('\u0000')) {
      throw DirectException(ModStatus.invalidArg.code, 'URI/token must be non-empty without NUL');
    }
  }

  static bool _modeCovers(AccessMode granted, AccessMode requested) =>
      granted == AccessMode.readWrite || requested == AccessMode.read;

  @override
  FilesystemCapabilities capabilities() => FilesystemCapabilities(
        supportsAppStorage: true,
        supportsUserDirs: true,
        supportsPickFiles: pickerDelegate != null,
        supportsPickDirectories: pickerDelegate != null,
        supportsSaveInPlace: pickerDelegate != null,
        supportsFileIo: true,
        supportsPersistableGrants: true,
        supportsRawPaths: true,
      );

  @override
  String standardPath(StandardPathKind kind) {
    final p = _paths[kind];
    if (p == null || p.isEmpty) {
      throw DirectException(ModStatus.notFound.code, 'standard path ${kind.name} unavailable');
    }
    return normalizeDirectoryPath(p);
  }

  @override
  Future<List<String>> pickFiles(FilePickerOptions opts, {NvCancelToken? cancelToken}) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<List<String>>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final delegate = pickerDelegate;
    if (delegate == null) {
      return Future<List<String>>.error(DirectException(ModStatus.unsupported.code, 'no file picker attached'));
    }
    final reqId = _nextReqId++;
    final completer = Completer<List<String>>();
    final unreg = cancelToken?.onCancel(() {
      try {
        delegate.cancel(reqId);
      } on Object catch (_) {}
      if (!completer.isCompleted) {
        completer.completeError(DirectException(ModStatus.cancelled.code, 'cancelled'));
      }
    });
    delegate.pickFiles(opts, requestId: reqId).then(
      (res) {
        unreg?.call();
        if (!completer.isCompleted) completer.complete(res ?? const <String>[]);
      },
      onError: (Object err, StackTrace st) {
        unreg?.call();
        if (!completer.isCompleted) completer.completeError(err, st);
      },
    );
    return completer.future;
  }

  @override
  Future<String?> saveFile(SaveFileOptions opts, {NvCancelToken? cancelToken}) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<String?>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final delegate = pickerDelegate;
    if (delegate == null) {
      return Future<String?>.error(DirectException(ModStatus.unsupported.code, 'no file picker attached'));
    }
    final reqId = _nextReqId++;
    final completer = Completer<String?>();
    final unreg = cancelToken?.onCancel(() {
      try {
        delegate.cancel(reqId);
      } on Object catch (_) {}
      if (!completer.isCompleted) {
        completer.completeError(DirectException(ModStatus.cancelled.code, 'cancelled'));
      }
    });
    delegate.saveFile(opts, requestId: reqId).then(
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

  static void _checkNotCancelled(NvCancelToken? cancelToken) {
    if (cancelToken?.isCancelled ?? false) {
      throw DirectException(ModStatus.cancelled.code, 'cancelled');
    }
  }

  @override
  Future<Uint8List> readFile(String uri, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(uri);
    final bytes = _files[uri];
    if (bytes == null) {
      throw DirectException(ModStatus.notFound.code, 'file not found: $uri');
    }
    return Uint8List.fromList(bytes);
  }

  @override
  Future<void> writeFile(String uri, Uint8List data, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(uri);
    _files[uri] = Uint8List.fromList(data);
  }

  @override
  Future<void> deleteFile(String uri, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(uri);
    if (_files.remove(uri) == null) {
      throw DirectException(ModStatus.notFound.code, 'file not found: $uri');
    }
  }

  @override
  Future<String> persistGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(uri);
    final token = 'mem-grant-${_nextGrantId++}';
    _grants[token] = (uri, mode, GrantState.granted);
    return token;
  }

  @override
  Future<String> resolveGrant(String token, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(token);
    final entry = _grants[token];
    if (entry == null) {
      throw DirectException(ModStatus.notFound.code, 'grant token not found: $token');
    }
    return entry.$1;
  }

  @override
  Future<GrantState> checkGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(uri);
    GrantState? fallback;
    for (final entry in _grants.values) {
      if (entry.$1 == uri && _modeCovers(entry.$2, mode)) {
        if (entry.$3 == GrantState.granted) return GrantState.granted;
        fallback = entry.$3;
      }
    }
    return fallback ?? GrantState.prompt;
  }

  @override
  Future<GrantState> requestGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(uri);
    final current = await checkGrant(uri, mode, cancelToken: cancelToken);
    if (current != GrantState.prompt) return current;
    _grants['mem-req-${_nextGrantId++}'] = (uri, mode, GrantState.granted);
    return GrantState.granted;
  }

  @override
  Future<void> releaseGrant(String token, {NvCancelToken? cancelToken}) async {
    _checkNotCancelled(cancelToken);
    _requireNonEmpty(token);
    if (_grants.remove(token) == null) {
      throw DirectException(ModStatus.notFound.code, 'grant token not found: $token');
    }
  }
}

/// Adapts any [FilesystemLocalProvider] into a zero-FFI [FilesystemClient].
extension FilesystemLocalProviderClientExt on FilesystemLocalProvider {
  /// Returns an in-process [FilesystemClient] backed by this provider (web-safe, zero FFI hop).
  FilesystemClient toClient() => FilesystemClient.inProcess(this);

  /// Registers this provider as the default in-process provider for `FilesystemClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(FilesystemDirectConstants.serviceId, this);
  }
}
