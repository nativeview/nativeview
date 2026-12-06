/// Thin platform-channel [FilePickerDelegate] bridging `MethodChannel('io.github.nativeview.filesystem')`.
library;

import 'package:flutter/services.dart' as services;
import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'common.dart';

/// Platform-channel [FilePickerDelegate] invoking `MethodChannel('io.github.nativeview.filesystem')`.
///
/// Maps `MissingPluginException` / `UNSUPPORTED` -> [ModStatus.unsupported], `null` / empty /
/// `CANCELLED` -> `null` (translated by [DartFilesystemHost] per `filesystem.nv.rs` to
/// `Ok(vec![])` for `pickFiles` and `Ok(None)` / `ModStatus.okNone` for `saveFile`), and
/// `PERMISSION_DENIED` -> [ModStatus.permissionDenied]. Never fakes picker success.
final class MethodChannelFilePickerDelegate implements FilePickerDelegate {
  MethodChannelFilePickerDelegate({
    services.MethodChannel? channel,
    this.onAsyncError,
  }) : channel = channel ?? defaultChannel;

  static const services.MethodChannel defaultChannel = services.MethodChannel('io.github.nativeview.filesystem');

  final services.MethodChannel channel;
  final DirectAdapterAsyncErrorHandler? onAsyncError;
  final Set<Future<void>> _pendingCancels = <Future<void>>{};

  /// Waits for all in-flight asynchronous `cancel` notifications to settle.
  Future<void> flushPending() => drainPendingAdapterOps(_pendingCancels);

  static List<Map<String, Object?>> _encodeFilters(List<FileFilter> filters) => <Map<String, Object?>>[
        for (final f in filters)
          <String, Object?>{
            'name': f.name,
            'extensions': f.extensions,
          },
      ];

  static Never _throwPlatformError(services.PlatformException e) {
    final code = e.code.toUpperCase();
    final msg = e.message ?? e.code;
    if (code == 'UNSUPPORTED') {
      throw DirectException(ModStatus.unsupported.code, msg);
    }
    if (code == 'PERMISSION_DENIED') {
      throw DirectException(ModStatus.permissionDenied.code, msg);
    }
    if (code == 'INVALID_ARG') {
      throw DirectException(ModStatus.invalidArg.code, msg);
    }
    if (code == 'NOT_FOUND') {
      throw DirectException(ModStatus.notFound.code, msg);
    }
    throw DirectException(ModStatus.ioError.code, msg);
  }

  @override
  Future<List<String>?> pickFiles(FilePickerOptions options, {int requestId = 0}) async {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
    try {
      final raw = await channel.invokeListMethod<String>(
        'pickFiles',
        <String, Object?>{
          'requestId': requestId,
          'title': options.title,
          'initialDir': options.initialDir,
          'allowMultiple': options.allowMultiple,
          'pickDirectories': options.pickDirectories,
          'filters': _encodeFilters(options.filters),
        },
      );
      if (raw == null || raw.isEmpty) {
        return null;
      }
      return List<String>.unmodifiable(raw);
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'file picker plugin not attached');
    } on services.PlatformException catch (e) {
      final code = e.code.toUpperCase();
      if (code == 'CANCELLED' || code == 'CANCELED') {
        return null;
      }
      _throwPlatformError(e);
    }
  }

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) async {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
    try {
      final raw = await channel.invokeMethod<String>(
        'saveFile',
        <String, Object?>{
          'requestId': requestId,
          'title': options.title,
          'defaultName': options.defaultName,
          'initialDir': options.initialDir,
          'filters': _encodeFilters(options.filters),
        },
      );
      if (raw == null || raw.isEmpty) {
        return null;
      }
      return raw;
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'save-file picker plugin not attached');
    } on services.PlatformException catch (e) {
      final code = e.code.toUpperCase();
      if (code == 'CANCELLED' || code == 'CANCELED') {
        return null;
      }
      _throwPlatformError(e);
    }
  }

  @override
  void cancel(int requestId) {
    if (requestId == 0 || !isFlutterServicesBindingInitialized()) {
      return;
    }
    trackPendingAdapterOp(
      _pendingCancels,
      channel.invokeMethod<void>('cancel', <String, Object?>{'requestId': requestId}),
      onAsyncError,
    );
  }
}
