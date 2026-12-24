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
import 'file_io.dart';
import 'filesystem_hybrid.generated.dart';

export 'file_io.dart' show mapFileSystemExceptionStatus, resolveNativeStandardPath;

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

  Future<T> _runCancellableIo<T>(int requestId, Future<T> Function() work) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<T>.error(DirectException(ModStatus.cancelled.code, 'filesystem request cancelled'));
    }
    final completer = Completer<T>();
    void cancelOp() {
      if (!completer.isCompleted) {
        completer.completeError(
          DirectException(ModStatus.cancelled.code, 'filesystem request cancelled'),
        );
      }
    }

    if (requestId != 0) {
      _pendingCancels.remove(requestId)?.call();
      _pendingCancels[requestId] = cancelOp;
    }

    Future<T>.sync(work).then(
      (value) {
        if (requestId != 0 && identical(_pendingCancels[requestId], cancelOp)) {
          _pendingCancels.remove(requestId);
        }
        if (!completer.isCompleted) {
          completer.complete(value);
        }
      },
      onError: (Object err, StackTrace st) {
        if (requestId != 0 && identical(_pendingCancels[requestId], cancelOp)) {
          _pendingCancels.remove(requestId);
        }
        if (!completer.isCompleted) {
          completer.completeError(_normalizeError(err), st);
        }
      },
    );
    return completer.future;
  }

  @override
  Future<Uint8List> readFile(NvSurfaceToken surface, String uri, {int requestId = 0}) =>
      _runCancellableIo<Uint8List>(requestId, () async {
        final path = normalizeUriToPath(uri);
        final type = await FileSystemEntity.type(path);
        if (type == FileSystemEntityType.notFound) {
          throw DirectException(ModStatus.notFound.code, 'file not found: $path');
        }
        if (type == FileSystemEntityType.directory) {
          throw DirectException(ModStatus.ioError.code, 'cannot read directory as file: $path');
        }
        try {
          return await File(path).readAsBytes();
        } on FileSystemException catch (e) {
          throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
        }
      });

  @override
  Future<void> writeFile(NvSurfaceToken surface, String uri, Uint8List data, {int requestId = 0}) =>
      _runCancellableIo<void>(requestId, () async {
        final path = normalizeUriToPath(uri);
        final type = await FileSystemEntity.type(path);
        if (type == FileSystemEntityType.directory) {
          throw DirectException(ModStatus.ioError.code, 'cannot write directory as file: $path');
        }
        try {
          await File(path).writeAsBytes(data, flush: true);
        } on FileSystemException catch (e) {
          throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
        }
      });

  @override
  Future<void> deleteFile(NvSurfaceToken surface, String uri, {int requestId = 0}) =>
      _runCancellableIo<void>(requestId, () async {
        final path = normalizeUriToPath(uri);
        final type = await FileSystemEntity.type(path, followLinks: false);
        if (type == FileSystemEntityType.notFound) {
          throw DirectException(ModStatus.notFound.code, 'file not found: $path');
        }
        if (type == FileSystemEntityType.directory) {
          throw DirectException(ModStatus.ioError.code, 'cannot delete directory with deleteFile: $path');
        }
        try {
          if (type == FileSystemEntityType.link) {
            await Link(path).delete();
          } else {
            await File(path).delete();
          }
        } on FileSystemException catch (e) {
          throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
        }
      });

  @override
  Future<String> persistGrant(NvSurfaceToken surface, String uri, AccessMode mode, {int requestId = 0}) =>
      _runCancellableIo<String>(requestId, () async {
        final path = normalizeUriToPath(uri);
        final type = await FileSystemEntity.type(path);
        if (type == FileSystemEntityType.notFound) {
          throw DirectException(ModStatus.notFound.code, 'path not found: $path');
        }
        if (await checkPathGrantAsync(path, mode) != GrantState.granted) {
          throw DirectException(ModStatus.permissionDenied.code, 'permission denied: $path');
        }
        try {
          return type == FileSystemEntityType.directory
              ? await Directory(path).resolveSymbolicLinks()
              : await File(path).resolveSymbolicLinks();
        } on FileSystemException catch (e) {
          throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
        }
      });

  @override
  Future<String> resolveGrant(NvSurfaceToken surface, String token, {int requestId = 0}) =>
      _runCancellableIo<String>(requestId, () async {
        final path = normalizeUriToPath(token);
        final type = await FileSystemEntity.type(path);
        if (type == FileSystemEntityType.notFound) {
          throw DirectException(ModStatus.notFound.code, 'grant target not found: $path');
        }
        try {
          return type == FileSystemEntityType.directory
              ? await Directory(path).resolveSymbolicLinks()
              : await File(path).resolveSymbolicLinks();
        } on FileSystemException catch (e) {
          throw DirectException(mapFileSystemExceptionStatus(e).code, e.message);
        }
      });

  @override
  Future<GrantState> checkGrant(NvSurfaceToken surface, String uri, AccessMode mode, {int requestId = 0}) =>
      _runCancellableIo<GrantState>(requestId, () async {
        final path = normalizeUriToPath(uri);
        return checkPathGrantAsync(path, mode);
      });

  @override
  Future<GrantState> requestGrant(NvSurfaceToken surface, String uri, AccessMode mode, {int requestId = 0}) =>
      checkGrant(surface, uri, mode, requestId: requestId);

  @override
  Future<void> releaseGrant(NvSurfaceToken surface, String token, {int requestId = 0}) =>
      _runCancellableIo<void>(requestId, () async {
        normalizeUriToPath(token);
      });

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

  static void _requireNonEmptyPath(String path) => requireNonEmptyPath(path);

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

  Future<T> _dispatch<T>(
    NvCancelToken? cancelToken,
    Future<T> Function(int reqId) call,
  ) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<T>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final reqId = _nextReqId++;
    final unreg = cancelToken?.onCancel(() => _host.cancel(reqId));
    return call(reqId).whenComplete(() => unreg?.call());
  }

  @override
  Future<List<String>> pickFiles(FilePickerOptions opts, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.pickFiles(nvSurfaceToken(), opts, requestId: reqId));

  @override
  Future<String?> saveFile(SaveFileOptions opts, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.saveFile(nvSurfaceToken(), opts, requestId: reqId));

  @override
  Future<Uint8List> readFile(String uri, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.readFile(nvSurfaceToken(), uri, requestId: reqId));

  @override
  Future<void> writeFile(String uri, Uint8List data, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.writeFile(nvSurfaceToken(), uri, data, requestId: reqId));

  @override
  Future<void> deleteFile(String uri, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.deleteFile(nvSurfaceToken(), uri, requestId: reqId));

  @override
  Future<String> persistGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.persistGrant(nvSurfaceToken(), uri, mode, requestId: reqId));

  @override
  Future<String> resolveGrant(String token, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.resolveGrant(nvSurfaceToken(), token, requestId: reqId));

  @override
  Future<GrantState> checkGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.checkGrant(nvSurfaceToken(), uri, mode, requestId: reqId));

  @override
  Future<GrantState> requestGrant(String uri, AccessMode mode, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.requestGrant(nvSurfaceToken(), uri, mode, requestId: reqId));

  @override
  Future<void> releaseGrant(String token, {NvCancelToken? cancelToken}) =>
      _dispatch(cancelToken, (reqId) => _host.releaseGrant(nvSurfaceToken(), token, requestId: reqId));
}
