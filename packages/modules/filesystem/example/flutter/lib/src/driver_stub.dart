import 'dart:typed_data';

import 'package:nativeview_filesystem_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'driver.dart';

/// Web-safe stub for `NativeFilesystemDriver` when `dart.library.io` is unavailable.
///
/// Reports `ModStatus.unsupported` honestly for every native `DartFilesystemHost` operation.
final class NativeFilesystemDriver implements FilesystemShowcaseDriver {
  NativeFilesystemDriver({
    ShowcaseFilePickerDelegate? pickerDelegate,
  });

  Never _unsupported() => throw DirectException(
        ModStatus.unsupported.code,
        'Native DartFilesystemHost is unsupported on Flutter Web',
      );

  @override
  String get workspaceRoot => '<unsupported on web>';

  @override
  String standardPath(StandardPathKind kind) => _unsupported();

  @override
  Future<List<String>> pickFiles(FilePickerOptions options, {int requestId = 0}) =>
      Future<List<String>>.error(
        DirectException(
          ModStatus.unsupported.code,
          'Native DartFilesystemHost is unsupported on Flutter Web',
        ),
      );

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) =>
      Future<String?>.error(
        DirectException(
          ModStatus.unsupported.code,
          'Native DartFilesystemHost is unsupported on Flutter Web',
        ),
      );

  @override
  void cancelPicker(int requestId) {}

  @override
  WorkspaceFileEntry writeFileBytes(String relativePath, Uint8List bytes) => _unsupported();

  @override
  WorkspaceFileEntry createDirectory(String relativePath) => _unsupported();

  @override
  Uint8List readFileBytes(String relativePath) => _unsupported();

  @override
  WorkspaceFileEntry statEntry(String relativePath) => _unsupported();

  @override
  List<WorkspaceFileEntry> listWorkspace() => _unsupported();

  @override
  bool deleteEntry(String relativePath) => _unsupported();

  @override
  void resetSandbox() => _unsupported();

  @override
  void dispose() {}
}
