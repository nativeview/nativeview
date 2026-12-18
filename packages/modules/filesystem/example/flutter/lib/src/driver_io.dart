import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'driver.dart';
import 'validation.dart';

/// Real `DartFilesystemHost` driver backed by `dart:io` in an isolated temporary sandbox folder.
final class NativeFilesystemDriver implements FilesystemShowcaseDriver {
  NativeFilesystemDriver({
    DartFilesystemHost? host,
    ShowcaseFilePickerDelegate? pickerDelegate,
    Directory? sandboxDirectory,
  })  : _ownsSandboxDir = sandboxDirectory == null,
        _sandboxDir = sandboxDirectory ??
            Directory.systemTemp.createTempSync('nv_fs_flutter_showcase_') {
    _resolvedRoot = normalizeDirectoryPath(_resolveCanonicalRoot(_sandboxDir));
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
    _client = _host.toClient();
    _seedSamples();
  }

  final bool _ownsSandboxDir;
  final Directory _sandboxDir;
  late final String _resolvedRoot;
  late final DartFilesystemHost _host;
  late final FilesystemClient _client;
  late final ShowcaseFilePickerDelegate _pickerDelegate;
  final Map<int, NvCancelToken> _activeTokens = <int, NvCancelToken>{};
  bool _disposed = false;

  DartFilesystemHost get host => _host;
  ShowcaseFilePickerDelegate get pickerDelegate => _pickerDelegate;

  static String _resolveCanonicalRoot(Directory dir) {
    try {
      return dir.resolveSymbolicLinksSync();
    } on FileSystemException {
      return dir.absolute.path;
    }
  }

  @override
  String get workspaceRoot => _resolvedRoot;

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
  String standardPath(StandardPathKind kind) => _client.standardPath(kind);

  @override
  Future<List<String>> pickFiles(FilePickerOptions options, {int requestId = 0}) {
    final token = NvCancelToken();
    if (requestId != 0) _activeTokens[requestId] = token;
    return _client.pickFiles(options, cancelToken: token).whenComplete(() {
      if (requestId != 0 && identical(_activeTokens[requestId], token)) {
        _activeTokens.remove(requestId);
      }
    });
  }

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) {
    final token = NvCancelToken();
    if (requestId != 0) _activeTokens[requestId] = token;
    return _client.saveFile(options, cancelToken: token).whenComplete(() {
      if (requestId != 0 && identical(_activeTokens[requestId], token)) {
        _activeTokens.remove(requestId);
      }
    });
  }

  @override
  void cancelPicker(int requestId) {
    final token = _activeTokens.remove(requestId);
    if (token != null) {
      token.cancel();
    } else {
      _host.cancel(requestId);
    }
  }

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
    if (_ownsSandboxDir && _sandboxDir.existsSync()) {
      try {
        _sandboxDir.deleteSync(recursive: true);
      } on FileSystemException catch (_) {}
    }
  }
}
