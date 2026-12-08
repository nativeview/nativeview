import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_filesystem_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'validation.dart';

export 'driver_stub.dart' if (dart.library.io) 'driver_io.dart';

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
