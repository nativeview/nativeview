/// Dart Direct-First Hybrid FFI Filesystem host leaf (`FilesystemProvider`) backed by real
/// `dart:io` standard path & file/directory APIs plus a pluggable async [FilePickerDelegate].
library;

import 'dart:async';
import 'dart:io';
import 'dart:isolate' show Isolate;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;

import 'adapter.dart';
import 'filesystem_hybrid.generated.dart';

/// Maps a `dart:io` [FileSystemException] onto the closest Direct-FFI [ModStatus].
ModStatus mapFileSystemExceptionStatus(FileSystemException error) {
  final code = error.osError?.errorCode;
  // POSIX ENOENT (2) / Windows ERROR_FILE_NOT_FOUND (2) / ERROR_PATH_NOT_FOUND (3)
  if (code == 2 || code == 3) {
    return ModStatus.notFound;
  }
  // POSIX EACCES (13) / EPERM (1) / Windows ERROR_ACCESS_DENIED (5)
  if (code == 1 || code == 5 || code == 13) {
    return ModStatus.permissionDenied;
  }
  return ModStatus.ioError;
}

/// Resolves [kind] using native OS conventions and `dart:io` environment / `Directory.systemTemp`.
String resolveNativeStandardPath(
  StandardPathKind kind, {
  String? operatingSystem,
  Map<String, String>? environment,
  String? tempDirectoryPath,
}) {
  final os = operatingSystem ?? Platform.operatingSystem;
  final env = environment ?? Platform.environment;

  String nonEmptyEnv(String key) => (env[key] ?? '').trim();

  if (kind == StandardPathKind.temp) {
    final tmp = normalizeDirectoryPath(tempDirectoryPath ?? Directory.systemTemp.path);
    if (tmp.isEmpty) {
      throw DirectException(ModStatus.ioError.code, 'temporary directory unavailable');
    }
    return tmp;
  }

  if (os == 'windows') {
    final localAppData = nonEmptyEnv('LOCALAPPDATA');
    final appData = nonEmptyEnv('APPDATA');
    final userProfile = nonEmptyEnv('USERPROFILE');
    final resolved = switch (kind) {
      StandardPathKind.data => localAppData.isNotEmpty ? localAppData : appData,
      StandardPathKind.cache =>
        localAppData.isNotEmpty ? '$localAppData\\Temp' : (tempDirectoryPath ?? Directory.systemTemp.path),
      StandardPathKind.config => appData.isNotEmpty ? appData : localAppData,
      StandardPathKind.documents => userProfile.isNotEmpty ? '$userProfile\\Documents' : '',
      StandardPathKind.downloads => userProfile.isNotEmpty ? '$userProfile\\Downloads' : '',
      StandardPathKind.temp => tempDirectoryPath ?? Directory.systemTemp.path,
    };
    final clean = normalizeDirectoryPath(resolved);
    if (clean.isEmpty) {
      throw DirectException(ModStatus.ioError.code, 'Windows standard path unavailable for ${kind.name}');
    }
    return clean;
  }

  if (os == 'macos') {
    final home = normalizeDirectoryPath(nonEmptyEnv('HOME'));
    if (home.isEmpty) {
      throw DirectException(ModStatus.ioError.code, 'HOME environment variable is unset');
    }
    return switch (kind) {
      StandardPathKind.data => '$home/Library/Application Support',
      StandardPathKind.cache => '$home/Library/Caches',
      StandardPathKind.config => '$home/Library/Preferences',
      StandardPathKind.documents => '$home/Documents',
      StandardPathKind.downloads => '$home/Downloads',
      StandardPathKind.temp => normalizeDirectoryPath(tempDirectoryPath ?? Directory.systemTemp.path),
    };
  }

  if (os == 'ios') {
    if (kind == StandardPathKind.downloads) {
      throw DirectException(ModStatus.unsupported.code, 'iOS does not expose a shared downloads directory');
    }
    final home = normalizeDirectoryPath(nonEmptyEnv('HOME'));
    if (home.isEmpty) {
      throw DirectException(ModStatus.unsupported.code, 'iOS standard path requires a platform resolver');
    }
    return switch (kind) {
      StandardPathKind.data => '$home/Library/Application Support',
      StandardPathKind.cache => '$home/Library/Caches',
      StandardPathKind.config => '$home/Library/Preferences',
      StandardPathKind.documents => '$home/Documents',
      StandardPathKind.downloads => throw DirectException(ModStatus.unsupported.code, 'unsupported'),
      StandardPathKind.temp => normalizeDirectoryPath(tempDirectoryPath ?? Directory.systemTemp.path),
    };
  }

  if (os == 'android') {
    throw DirectException(
      ModStatus.unsupported.code,
      'Android standard path ${kind.name} requires a platform resolver',
    );
  }

  // Linux & other POSIX systems: follow the XDG Base Directory Specification.
  final home = normalizeDirectoryPath(nonEmptyEnv('HOME'));
  String xdgOr(String envKey, String fallbackSuffix) {
    final explicit = normalizeDirectoryPath(nonEmptyEnv(envKey));
    if (explicit.isNotEmpty) {
      return explicit;
    }
    if (home.isEmpty) {
      throw DirectException(ModStatus.ioError.code, 'HOME and $envKey are unset');
    }
    return '$home/$fallbackSuffix';
  }

  return switch (kind) {
    StandardPathKind.data => xdgOr('XDG_DATA_HOME', '.local/share'),
    StandardPathKind.cache => xdgOr('XDG_CACHE_HOME', '.cache'),
    StandardPathKind.config => xdgOr('XDG_CONFIG_HOME', '.config'),
    StandardPathKind.documents => xdgOr('XDG_DOCUMENTS_DIR', 'Documents'),
    StandardPathKind.downloads => xdgOr('XDG_DOWNLOAD_DIR', 'Downloads'),
    StandardPathKind.temp => normalizeDirectoryPath(tempDirectoryPath ?? Directory.systemTemp.path),
  };
}

/// Dart Direct-FFI [FilesystemProvider] with real `dart:io` paths/files and cancellable pickers.
final class DartFilesystemHost extends FilesystemProvider {
  DartFilesystemHost({
    StandardPathResolver? standardPathResolver,
    FilePickerDelegate? pickerDelegate,
  })  : _standardPathResolver = standardPathResolver,
        _pickerDelegate = pickerDelegate;

  static const int _maxCancelTombstones = 256;
  static int _atomicTmpCounter = 0;

  final StandardPathResolver? _standardPathResolver;
  FilePickerDelegate? _pickerDelegate;
  final Map<int, void Function()> _pendingCancels = <int, void Function()>{};
  final Set<int> _cancelledTombstones = <int>{};

  FilePickerDelegate? get pickerDelegate => _pickerDelegate;

  /// Attaches or detaches (`null`) the interactive file picker delegate.
  void attachPicker(FilePickerDelegate? delegate) {
    _pickerDelegate = delegate;
  }

  /// Number of in-flight async picker operations currently tracked by `requestId`.
  int get pendingRequestCount => _pendingCancels.length;

  @override
  FilesystemCapabilities capabilities(NvSurfaceToken surface) {
    final hasPicker = _pickerDelegate != null;
    return FilesystemCapabilities(
      supportsAppStorage: true,
      supportsUserDirs: !Platform.isIOS,
      supportsPickFiles: hasPicker,
      supportsPickDirectories: hasPicker,
      supportsSaveInPlace: hasPicker,
      supportsFileIo: true,
      supportsPersistableGrants: true,
      supportsRawPaths: true,
    );
  }

  @override
  String standardPath(NvSurfaceToken surface, StandardPathKind kind) {
    final override = _standardPathResolver?.call(kind);
    if (override != null) {
      final clean = normalizeDirectoryPath(override);
      if (clean.isEmpty) {
        throw DirectException(ModStatus.ioError.code, 'standard path resolver returned empty path');
      }
      return clean;
    }
    return resolveNativeStandardPath(kind);
  }

  @override
  Future<List<String>> pickFiles(NvSurfaceToken surface, FilePickerOptions opts, {int requestId = 0}) {
    final delegate = _pickerDelegate;
    if (delegate == null) {
      return Future<List<String>>.error(
        DirectException(ModStatus.unsupported.code, 'no file picker delegate attached'),
      );
    }
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<List<String>>.error(
        DirectException(ModStatus.cancelled.code, 'file picker request cancelled'),
      );
    }

    final completer = Completer<List<String>>();
    void cancelOp() {
      try {
        delegate.cancel(requestId);
      } on Object catch (_) {}
      if (!completer.isCompleted) {
        completer.completeError(
          DirectException(ModStatus.cancelled.code, 'file picker request cancelled'),
        );
      }
    }

    if (requestId != 0) {
      _pendingCancels.remove(requestId)?.call();
      _pendingCancels[requestId] = cancelOp;
    }

    final Future<List<String>?> op;
    try {
      op = delegate.pickFiles(opts, requestId: requestId);
    } on Object catch (err, st) {
      if (requestId != 0) {
        _pendingCancels.remove(requestId);
      }
      completer.completeError(_normalizeError(err), st);
      return completer.future;
    }

    unawaited(
      op.then(
        (paths) {
          if (requestId != 0 && identical(_pendingCancels[requestId], cancelOp)) {
            _pendingCancels.remove(requestId);
          }
          if (completer.isCompleted) {
            return;
          }
          if (paths == null) {
            completer.complete(const <String>[]);
            return;
          }
          completer.complete(List<String>.unmodifiable(paths));
        },
        onError: (Object err, StackTrace st) {
          if (requestId != 0 && identical(_pendingCancels[requestId], cancelOp)) {
            _pendingCancels.remove(requestId);
          }
          if (!completer.isCompleted) {
            completer.completeError(_normalizeError(err), st);
          }
        },
      ),
    );
    return completer.future;
  }

  @override
  Future<String?> saveFile(NvSurfaceToken surface, SaveFileOptions opts, {int requestId = 0}) {
    final delegate = _pickerDelegate;
    if (delegate == null) {
      return Future<String?>.error(
        DirectException(ModStatus.unsupported.code, 'no file picker delegate attached'),
      );
    }
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<String?>.error(
        DirectException(ModStatus.cancelled.code, 'save file request cancelled'),
      );
    }

    final completer = Completer<String?>();
    void cancelOp() {
      try {
        delegate.cancel(requestId);
      } on Object catch (_) {}
      if (!completer.isCompleted) {
        completer.completeError(
          DirectException(ModStatus.cancelled.code, 'save file request cancelled'),
        );
      }
    }

    if (requestId != 0) {
      _pendingCancels.remove(requestId)?.call();
      _pendingCancels[requestId] = cancelOp;
    }

    final Future<String?> op;
    try {
      op = delegate.saveFile(opts, requestId: requestId);
    } on Object catch (err, st) {
      if (requestId != 0) {
        _pendingCancels.remove(requestId);
      }
      completer.completeError(_normalizeError(err), st);
      return completer.future;
    }

    unawaited(
      op.then(
        (path) {
          if (requestId != 0 && identical(_pendingCancels[requestId], cancelOp)) {
            _pendingCancels.remove(requestId);
          }
          if (completer.isCompleted) {
            return;
          }
          if (path == null || path.isEmpty) {
            completer.complete(null);
            return;
          }
          completer.complete(path);
        },
        onError: (Object err, StackTrace st) {
          if (requestId != 0 && identical(_pendingCancels[requestId], cancelOp)) {
            _pendingCancels.remove(requestId);
          }
          if (!completer.isCompleted) {
            completer.completeError(_normalizeError(err), st);
          }
        },
      ),
    );
    return completer.future;
  }

  static String _normalizeUriToPath(String uri) {
    _requireNonEmptyPath(uri);
    if (uri.startsWith('file://')) {
      final parsed = Uri.tryParse(uri);
      if (parsed == null) {
        throw DirectException(ModStatus.invalidArg.code, 'malformed file URI');
      }
      final filePath = parsed.toFilePath(windows: Platform.isWindows);
      _requireNonEmptyPath(filePath);
      return filePath;
    }
    final schemeIdx = uri.indexOf('://');
    if (schemeIdx >= 2) {
      throw DirectException(ModStatus.unsupported.code, 'unsupported URI scheme: $uri');
    }
    return uri;
  }

  static GrantState _checkPathGrantSync(String path, AccessMode mode) {
    final type = FileSystemEntity.typeSync(path);
    if (type == FileSystemEntityType.notFound) {
      return GrantState.denied;
    }
    if (type == FileSystemEntityType.directory) {
      try {
        Directory(path).listSync(followLinks: false);
        return GrantState.granted;
      } on FileSystemException {
        return GrantState.denied;
      }
    }
    try {
      final raf = File(path).openSync(
        mode: mode == AccessMode.read ? FileMode.read : FileMode.append,
      );
      raf.closeSync();
      return GrantState.granted;
    } on FileSystemException {
      return GrantState.denied;
    }
  }

  @override
  Future<Uint8List> readFile(NvSurfaceToken surface, String uri, {int requestId = 0}) async {
    final path = _normalizeUriToPath(uri);
    try {
      return await File(path).readAsBytes();
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  @override
  Future<void> writeFile(NvSurfaceToken surface, String uri, Uint8List data, {int requestId = 0}) async {
    final path = _normalizeUriToPath(uri);
    try {
      await File(path).writeAsBytes(data, flush: true);
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  @override
  Future<void> deleteFile(NvSurfaceToken surface, String uri, {int requestId = 0}) async {
    final path = _normalizeUriToPath(uri);
    try {
      await File(path).delete();
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  @override
  Future<String> persistGrant(NvSurfaceToken surface, String uri, AccessMode mode, {int requestId = 0}) async {
    final path = _normalizeUriToPath(uri);
    final type = FileSystemEntity.typeSync(path);
    if (type == FileSystemEntityType.notFound) {
      throw DirectException(ModStatus.notFound.code, 'path not found: $path');
    }
    if (_checkPathGrantSync(path, mode) != GrantState.granted) {
      throw DirectException(ModStatus.permissionDenied.code, 'permission denied: $path');
    }
    try {
      return type == FileSystemEntityType.directory
          ? Directory(path).resolveSymbolicLinksSync()
          : File(path).resolveSymbolicLinksSync();
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  @override
  Future<String> resolveGrant(NvSurfaceToken surface, String token, {int requestId = 0}) async {
    final path = _normalizeUriToPath(token);
    final type = FileSystemEntity.typeSync(path);
    if (type == FileSystemEntityType.notFound) {
      throw DirectException(ModStatus.notFound.code, 'grant target not found: $path');
    }
    try {
      return type == FileSystemEntityType.directory
          ? Directory(path).resolveSymbolicLinksSync()
          : File(path).resolveSymbolicLinksSync();
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  @override
  Future<GrantState> checkGrant(NvSurfaceToken surface, String uri, AccessMode mode, {int requestId = 0}) async {
    final path = _normalizeUriToPath(uri);
    return _checkPathGrantSync(path, mode);
  }

  @override
  Future<GrantState> requestGrant(NvSurfaceToken surface, String uri, AccessMode mode, {int requestId = 0}) =>
      checkGrant(surface, uri, mode, requestId: requestId);

  @override
  Future<void> releaseGrant(NvSurfaceToken surface, String token, {int requestId = 0}) async {
    _normalizeUriToPath(token);
  }

  @override
  void cancel(int requestId) {
    if (requestId == 0) {
      return;
    }
    final active = _pendingCancels.remove(requestId);
    if (active != null) {
      active();
      return;
    }
    if (_cancelledTombstones.length >= _maxCancelTombstones) {
      _cancelledTombstones.remove(_cancelledTombstones.first);
    }
    _cancelledTombstones.add(requestId);
  }

  /// Ensures [path] exists as a directory (creating parent directories recursively).
  Directory ensureDirectorySync(String path) {
    _requireNonEmptyPath(path);
    try {
      final dir = Directory(path);
      if (!dir.existsSync()) {
        dir.createSync(recursive: true);
      }
      return dir;
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  /// Reads all bytes from [path] using `dart:io`.
  Uint8List readFileBytesSync(String path) {
    _requireNonEmptyPath(path);
    try {
      return File(path).readAsBytesSync();
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  /// Atomically writes [bytes] to [path] via a sibling temp file + rename.
  void writeFileBytesAtomicSync(String path, Uint8List bytes) {
    _requireNonEmptyPath(path);
    final target = File(path);
    final parent = target.parent;
    final tmp = File('${target.path}.nv-tmp-$pid-${Isolate.current.hashCode}-${++_atomicTmpCounter}');
    try {
      if (!parent.existsSync()) {
        parent.createSync(recursive: true);
      }
      tmp.writeAsBytesSync(bytes, flush: true);
      tmp.renameSync(target.path);
    } on FileSystemException catch (e) {
      if (tmp.existsSync()) {
        try {
          tmp.deleteSync();
        } on Object catch (_) {}
      }
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  /// Reports whether a file, directory, or link exists at [path].
  bool existsSync(String path) {
    _requireNonEmptyPath(path);
    return FileSystemEntity.typeSync(path) != FileSystemEntityType.notFound;
  }

  /// Lists sorted child paths directly inside directory [path].
  List<String> listDirectorySync(String path) {
    _requireNonEmptyPath(path);
    try {
      final entries = Directory(path).listSync(followLinks: false).map((e) => e.path).toList()..sort();
      return entries;
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  /// Deletes a file or directory at [path]; returns `false` if already absent.
  bool deleteEntrySync(String path, {bool recursive = false}) {
    _requireNonEmptyPath(path);
    final type = FileSystemEntity.typeSync(path, followLinks: false);
    if (type == FileSystemEntityType.notFound) {
      return false;
    }
    try {
      if (type == FileSystemEntityType.directory) {
        Directory(path).deleteSync(recursive: recursive);
      } else if (type == FileSystemEntityType.link) {
        Link(path).deleteSync();
      } else {
        File(path).deleteSync();
      }
      return true;
    } on FileSystemException catch (e) {
      throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
    }
  }

  static void _requireNonEmptyPath(String path) {
    if (path.isEmpty || path.contains('\u0000')) {
      throw DirectException(ModStatus.invalidArg.code, 'filesystem path must be non-empty without NUL');
    }
  }

  static Object _normalizeError(Object err) {
    if (err is DirectException) {
      return err;
    }
    if (err is FileSystemException) {
      return DirectException(mapFileSystemExceptionStatus(err).code, err.message);
    }
    return err;
  }

  /// Returns an in-process [FilesystemClient] backed by this native `dart:io` host.
  FilesystemClient toClient() => FilesystemClient.inProcess(_DartHostLocalProvider(this));

  /// Registers this host as the default in-process provider for `FilesystemClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(
      FilesystemDirectConstants.serviceId,
      _DartHostLocalProvider(this),
    );
  }
}

final class _DartHostLocalProvider implements FilesystemLocalProvider {
  _DartHostLocalProvider(this._host);
  final DartFilesystemHost _host;
  int _nextReqId = 1;

  @override
  FilesystemCapabilities capabilities() => _host.capabilities(nvSurfaceToken());

  @override
  String standardPath(StandardPathKind kind) => _host.standardPath(nvSurfaceToken(), kind);

  @override
  Future<List<String>> pickFiles(FilePickerOptions opts, {NvCancelToken? cancelToken}) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<List<String>>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final reqId = _nextReqId++;
    final unreg = cancelToken?.onCancel(() => _host.cancel(reqId));
    return _host.pickFiles(nvSurfaceToken(), opts, requestId: reqId).whenComplete(() => unreg?.call());
  }

  @override
  Future<String?> saveFile(SaveFileOptions opts, {NvCancelToken? cancelToken}) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<String?>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final reqId = _nextReqId++;
    final unreg = cancelToken?.onCancel(() => _host.cancel(reqId));
    return _host.saveFile(nvSurfaceToken(), opts, requestId: reqId).whenComplete(() => unreg?.call());
  }

  @override
  Future<Uint8List> readFile(String uri, {NvCancelToken? cancelToken}) =>
      _host.readFile(nvSurfaceToken(), uri, requestId: _nextReqId++);

  @override
  Future<void> writeFile(String uri, Uint8List data, {NvCancelToken? cancelToken}) =>
      _host.writeFile(nvSurfaceToken(), uri, data, requestId: _nextReqId++);

  @override
  Future<void> deleteFile(String uri, {NvCancelToken? cancelToken}) =>
      _host.deleteFile(nvSurfaceToken(), uri, requestId: _nextReqId++);

  @override
  Future<String> persistGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) =>
      _host.persistGrant(nvSurfaceToken(), uri, mode, requestId: _nextReqId++);

  @override
  Future<String> resolveGrant(String token, {NvCancelToken? cancelToken}) =>
      _host.resolveGrant(nvSurfaceToken(), token, requestId: _nextReqId++);

  @override
  Future<GrantState> checkGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) =>
      _host.checkGrant(nvSurfaceToken(), uri, mode, requestId: _nextReqId++);

  @override
  Future<GrantState> requestGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) =>
      _host.requestGrant(nvSurfaceToken(), uri, mode, requestId: _nextReqId++);

  @override
  Future<void> releaseGrant(String token, {NvCancelToken? cancelToken}) =>
      _host.releaseGrant(nvSurfaceToken(), token, requestId: _nextReqId++);
}
