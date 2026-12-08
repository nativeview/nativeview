import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';
import 'package:nativeview_host/ffi.dart' show nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'validation.dart';

/// Metadata entry for a file or directory inside a showcase sandbox workspace.
final class WorkspaceFileEntry {
  const WorkspaceFileEntry({
    required this.relativePath,
    required this.fullPath,
    required this.isDirectory,
    required this.sizeBytes,
  });

  final String relativePath;
  final String fullPath;
  final bool isDirectory;
  final int sizeBytes;
}

/// Pluggable driver abstracting native `DartFilesystemHost` vs pure in-memory sandbox execution.
abstract interface class FilesystemShowcaseDriver {
  String get workspaceRoot;
  String standardPath(StandardPathKind kind);
  Future<List<String>> pickFiles(FilePickerOptions options, {int requestId = 0});
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0});
  void cancelPicker(int requestId);
  WorkspaceFileEntry writeFileBytes(String relativePath, Uint8List bytes);
  WorkspaceFileEntry createDirectory(String relativePath);
  Uint8List readFileBytes(String relativePath);
  WorkspaceFileEntry statEntry(String relativePath);
  List<WorkspaceFileEntry> listWorkspace();
  bool deleteEntry(String relativePath);
  void resetSandbox();
  void dispose();
}

/// Interactive/testable [FilePickerDelegate] attached to [DartFilesystemHost].
final class ShowcaseFilePickerDelegate implements FilePickerDelegate {
  ShowcaseFilePickerDelegate({
    required this.defaultPathsProvider,
    this.onPick,
    this.onSave,
  });

  final List<String> Function() defaultPathsProvider;
  Future<List<String>?> Function(FilePickerOptions options, int requestId)? onPick;
  Future<String?> Function(SaveFileOptions options, int requestId)? onSave;
  final List<int> cancelledRequestIds = <int>[];

  @override
  Future<List<String>?> pickFiles(FilePickerOptions options, {int requestId = 0}) {
    final handler = onPick;
    if (handler != null) {
      return handler(options, requestId);
    }
    if (options.pickDirectories) {
      return Future<List<String>?>.value(<String>[options.initialDir ?? '/tmp']);
    }
    final candidates = defaultPathsProvider();
    if (candidates.isEmpty) {
      return Future<List<String>?>.value(const <String>[]);
    }
    return Future<List<String>?>.value(
      options.allowMultiple ? List<String>.of(candidates) : <String>[candidates.first],
    );
  }

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) {
    final handler = onSave;
    if (handler != null) {
      return handler(options, requestId);
    }
    final dir = normalizeDirectoryPath(options.initialDir ?? '/tmp');
    final name = (options.defaultName == null || options.defaultName!.isEmpty)
        ? 'export.txt'
        : options.defaultName!;
    return Future<String?>.value('$dir/$name');
  }

  @override
  void cancel(int requestId) {
    cancelledRequestIds.add(requestId);
  }
}

/// Real `DartFilesystemHost` driver backed by `dart:io` in an isolated temporary sandbox folder.
final class NativeFilesystemDriver implements FilesystemShowcaseDriver {
  NativeFilesystemDriver({
    DartFilesystemHost? host,
    ShowcaseFilePickerDelegate? pickerDelegate,
    Directory? sandboxDirectory,
  }) : _sandboxDir = sandboxDirectory ??
            Directory.systemTemp.createTempSync('nv_fs_flutter_showcase_') {
    _pickerDelegate = pickerDelegate ??
        ShowcaseFilePickerDelegate(
          defaultPathsProvider: () => listWorkspace()
              .where((entry) => !entry.isDirectory)
              .map((entry) => entry.fullPath)
              .toList(),
        );
    _host = host ?? DartFilesystemHost(pickerDelegate: _pickerDelegate);
    if (_host.pickerDelegate == null) {
      _host.attachPicker(_pickerDelegate);
    }
    _seedSamples();
  }

  final Directory _sandboxDir;
  late final DartFilesystemHost _host;
  late final ShowcaseFilePickerDelegate _pickerDelegate;
  bool _disposed = false;

  DartFilesystemHost get host => _host;
  ShowcaseFilePickerDelegate get pickerDelegate => _pickerDelegate;

  @override
  String get workspaceRoot => normalizeDirectoryPath(_sandboxDir.path);

  String _resolveInsideSandbox(String relativePath) {
    final err = validateWorkspaceRelativePath(relativePath);
    if (err != null) {
      throw DirectException(ModStatus.invalidArg.code, err);
    }
    return '$workspaceRoot/$relativePath';
  }

  void _seedSamples() {
    writeFileBytes(
      'welcome.txt',
      Uint8List.fromList(utf8.encode('NativeView Filesystem Flutter Showcase\n')),
    );
    writeFileBytes(
      'notes/checklist.md',
      Uint8List.fromList(utf8.encode('- Standard paths\n- Pickers\n- Sandboxed I/O\n')),
    );
  }

  @override
  String standardPath(StandardPathKind kind) => _host.standardPath(nvSurfaceToken(), kind);

  @override
  Future<List<String>> pickFiles(FilePickerOptions options, {int requestId = 0}) =>
      _host.pickFiles(nvSurfaceToken(), options, requestId: requestId);

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) =>
      _host.saveFile(nvSurfaceToken(), options, requestId: requestId);

  @override
  void cancelPicker(int requestId) => _host.cancel(requestId);

  @override
  WorkspaceFileEntry writeFileBytes(String relativePath, Uint8List bytes) {
    final full = _resolveInsideSandbox(relativePath);
    _host.writeFileBytesAtomicSync(full, bytes);
    return statEntry(relativePath);
  }

  @override
  WorkspaceFileEntry createDirectory(String relativePath) {
    final full = _resolveInsideSandbox(relativePath);
    _host.ensureDirectorySync(full);
    return statEntry(relativePath);
  }

  @override
  Uint8List readFileBytes(String relativePath) {
    final full = _resolveInsideSandbox(relativePath);
    return _host.readFileBytesSync(full);
  }

  @override
  WorkspaceFileEntry statEntry(String relativePath) {
    final full = _resolveInsideSandbox(relativePath);
    if (!_host.existsSync(full)) {
      throw DirectException(ModStatus.notFound.code, "Entry '$relativePath' not found");
    }
    final stat = FileStat.statSync(full);
    return WorkspaceFileEntry(
      relativePath: relativePath,
      fullPath: full,
      isDirectory: stat.type == FileSystemEntityType.directory,
      sizeBytes: stat.type == FileSystemEntityType.directory ? 0 : stat.size,
    );
  }

  @override
  List<WorkspaceFileEntry> listWorkspace() {
    if (!_sandboxDir.existsSync()) {
      return const <WorkspaceFileEntry>[];
    }
    final entries = <WorkspaceFileEntry>[];
    final prefix = '$workspaceRoot/';
    void walk(String dirPath) {
      for (final childPath in _host.listDirectorySync(dirPath)) {
        final normalized = childPath.replaceAll(r'\', '/');
        if (!normalized.startsWith(prefix)) continue;
        final rel = normalized.substring(prefix.length);
        final stat = FileStat.statSync(childPath);
        final isDir = stat.type == FileSystemEntityType.directory;
        entries.add(
          WorkspaceFileEntry(
            relativePath: rel,
            fullPath: childPath,
            isDirectory: isDir,
            sizeBytes: isDir ? 0 : stat.size,
          ),
        );
        if (isDir) {
          walk(childPath);
        }
      }
    }

    walk(workspaceRoot);
    entries.sort((a, b) => a.relativePath.compareTo(b.relativePath));
    return entries;
  }

  @override
  bool deleteEntry(String relativePath) {
    final full = _resolveInsideSandbox(relativePath);
    return _host.deleteEntrySync(full, recursive: true);
  }

  @override
  void resetSandbox() {
    if (_sandboxDir.existsSync()) {
      for (final child in _host.listDirectorySync(workspaceRoot)) {
        _host.deleteEntrySync(child, recursive: true);
      }
    } else {
      _host.ensureDirectorySync(workspaceRoot);
    }
    _seedSamples();
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    if (_sandboxDir.existsSync()) {
      try {
        _sandboxDir.deleteSync(recursive: true);
      } on FileSystemException catch (_) {}
    }
  }
}

/// Pure in-memory driver (zero disk I/O) for offline demos and deterministic widget tests.
final class InMemoryFilesystemDriver implements FilesystemShowcaseDriver {
  InMemoryFilesystemDriver({
    Map<StandardPathKind, String>? standardPaths,
    this.onPick,
    this.onSave,
  }) : _standardPaths = <StandardPathKind, String>{
          StandardPathKind.data: '/mem/data',
          StandardPathKind.cache: '/mem/cache',
          StandardPathKind.config: '/mem/config',
          StandardPathKind.temp: '/mem/tmp',
          StandardPathKind.documents: '/mem/documents',
          StandardPathKind.downloads: '/mem/downloads',
          ...?standardPaths,
        } {
    _seedSamples();
  }

  final Map<StandardPathKind, String> _standardPaths;
  final Map<String, Uint8List> _files = <String, Uint8List>{};
  final Set<String> _dirs = <String>{};
  final Map<int, Completer<List<String>>> _pendingPicks = <int, Completer<List<String>>>{};
  final Map<int, Completer<String?>> _pendingSaves = <int, Completer<String?>>{};
  final List<int> cancelledRequestIds = <int>[];
  final List<FilePickerOptions> recordedPickOptions = <FilePickerOptions>[];
  final List<SaveFileOptions> recordedSaveOptions = <SaveFileOptions>[];

  Future<List<String>?> Function(FilePickerOptions options, int requestId)? onPick;
  Future<String?> Function(SaveFileOptions options, int requestId)? onSave;

  @override
  String get workspaceRoot => '/mem/sandbox';

  void _seedSamples() {
    writeFileBytes(
      'welcome.txt',
      Uint8List.fromList(utf8.encode('In-memory NativeView Filesystem Sandbox\n')),
    );
    writeFileBytes(
      'notes/checklist.md',
      Uint8List.fromList(utf8.encode('- Standard paths\n- Pickers\n- Validation\n')),
    );
  }

  @override
  String standardPath(StandardPathKind kind) {
    final path = _standardPaths[kind];
    if (path == null || path.isEmpty) {
      throw DirectException(ModStatus.notFound.code, 'Standard path ${kind.name} unavailable');
    }
    return normalizeDirectoryPath(path);
  }

  @override
  Future<List<String>> pickFiles(FilePickerOptions options, {int requestId = 0}) {
    recordedPickOptions.add(options);
    final handler = onPick;
    if (handler != null) {
      final completer = Completer<List<String>>();
      if (requestId != 0) {
        _pendingPicks[requestId] = completer;
      }
      unawaited(
        handler(options, requestId).then(
          (result) {
            _pendingPicks.remove(requestId);
            if (!completer.isCompleted) {
              completer.complete(result ?? const <String>[]);
            }
          },
          onError: (Object err, StackTrace st) {
            _pendingPicks.remove(requestId);
            if (!completer.isCompleted) {
              completer.completeError(err, st);
            }
          },
        ),
      );
      return completer.future;
    }
    if (options.pickDirectories) {
      return Future<List<String>>.value(<String>[options.initialDir ?? workspaceRoot]);
    }
    final sortedFiles = _files.keys.toList()..sort();
    if (sortedFiles.isEmpty) {
      return Future<List<String>>.value(const <String>[]);
    }
    final fullPaths = sortedFiles.map((rel) => '$workspaceRoot/$rel').toList();
    return Future<List<String>>.value(
      options.allowMultiple ? fullPaths : <String>[fullPaths.first],
    );
  }

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) {
    recordedSaveOptions.add(options);
    final handler = onSave;
    if (handler != null) {
      final completer = Completer<String?>();
      if (requestId != 0) {
        _pendingSaves[requestId] = completer;
      }
      unawaited(
        handler(options, requestId).then(
          (result) {
            _pendingSaves.remove(requestId);
            if (!completer.isCompleted) {
              completer.complete(result);
            }
          },
          onError: (Object err, StackTrace st) {
            _pendingSaves.remove(requestId);
            if (!completer.isCompleted) {
              completer.completeError(err, st);
            }
          },
        ),
      );
      return completer.future;
    }
    final dir = normalizeDirectoryPath(options.initialDir ?? workspaceRoot);
    final name = (options.defaultName == null || options.defaultName!.isEmpty)
        ? 'export.txt'
        : options.defaultName!;
    return Future<String?>.value('$dir/$name');
  }

  @override
  void cancelPicker(int requestId) {
    if (requestId == 0) return;
    cancelledRequestIds.add(requestId);
    final pick = _pendingPicks.remove(requestId);
    if (pick != null && !pick.isCompleted) {
      pick.completeError(DirectException(ModStatus.cancelled.code, 'picker request cancelled'));
    }
    final save = _pendingSaves.remove(requestId);
    if (save != null && !save.isCompleted) {
      save.completeError(DirectException(ModStatus.cancelled.code, 'save request cancelled'));
    }
  }

  void _ensureParentDirs(String relativePath) {
    final parts = relativePath.split('/');
    for (var i = 1; i < parts.length; i++) {
      _dirs.add(parts.sublist(0, i).join('/'));
    }
  }

  @override
  WorkspaceFileEntry writeFileBytes(String relativePath, Uint8List bytes) {
    final err = validateWorkspaceRelativePath(relativePath);
    if (err != null) {
      throw DirectException(ModStatus.invalidArg.code, err);
    }
    _ensureParentDirs(relativePath);
    _dirs.remove(relativePath);
    _files[relativePath] = Uint8List.fromList(bytes);
    return statEntry(relativePath);
  }

  @override
  WorkspaceFileEntry createDirectory(String relativePath) {
    final err = validateWorkspaceRelativePath(relativePath);
    if (err != null) {
      throw DirectException(ModStatus.invalidArg.code, err);
    }
    _ensureParentDirs(relativePath);
    _dirs.add(relativePath);
    return statEntry(relativePath);
  }

  @override
  Uint8List readFileBytes(String relativePath) {
    final err = validateWorkspaceRelativePath(relativePath);
    if (err != null) {
      throw DirectException(ModStatus.invalidArg.code, err);
    }
    final bytes = _files[relativePath];
    if (bytes == null) {
      throw DirectException(ModStatus.notFound.code, "File '$relativePath' not found");
    }
    return Uint8List.fromList(bytes);
  }

  @override
  WorkspaceFileEntry statEntry(String relativePath) {
    final err = validateWorkspaceRelativePath(relativePath);
    if (err != null) {
      throw DirectException(ModStatus.invalidArg.code, err);
    }
    if (_files.containsKey(relativePath)) {
      return WorkspaceFileEntry(
        relativePath: relativePath,
        fullPath: '$workspaceRoot/$relativePath',
        isDirectory: false,
        sizeBytes: _files[relativePath]!.length,
      );
    }
    if (_dirs.contains(relativePath)) {
      return WorkspaceFileEntry(
        relativePath: relativePath,
        fullPath: '$workspaceRoot/$relativePath',
        isDirectory: true,
        sizeBytes: 0,
      );
    }
    throw DirectException(ModStatus.notFound.code, "Entry '$relativePath' not found");
  }

  @override
  List<WorkspaceFileEntry> listWorkspace() {
    final entries = <WorkspaceFileEntry>[
      for (final dir in _dirs)
        WorkspaceFileEntry(
          relativePath: dir,
          fullPath: '$workspaceRoot/$dir',
          isDirectory: true,
          sizeBytes: 0,
        ),
      for (final entry in _files.entries)
        WorkspaceFileEntry(
          relativePath: entry.key,
          fullPath: '$workspaceRoot/${entry.key}',
          isDirectory: false,
          sizeBytes: entry.value.length,
        ),
    ];
    entries.sort((a, b) => a.relativePath.compareTo(b.relativePath));
    return entries;
  }

  @override
  bool deleteEntry(String relativePath) {
    final err = validateWorkspaceRelativePath(relativePath);
    if (err != null) {
      throw DirectException(ModStatus.invalidArg.code, err);
    }
    var removed = _files.remove(relativePath) != null;
    if (_dirs.remove(relativePath)) {
      removed = true;
      final prefix = '$relativePath/';
      _files.removeWhere((key, _) => key.startsWith(prefix));
      _dirs.removeWhere((dir) => dir.startsWith(prefix));
    }
    return removed;
  }

  @override
  void resetSandbox() {
    _files.clear();
    _dirs.clear();
    _seedSamples();
  }

  @override
  void dispose() {}
}
