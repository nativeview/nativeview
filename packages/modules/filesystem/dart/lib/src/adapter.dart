/// Web-safe (zero `dart:ffi`, zero `dart:io`) Filesystem delegate contracts and path helpers.
library;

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
