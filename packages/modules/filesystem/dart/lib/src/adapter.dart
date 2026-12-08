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
