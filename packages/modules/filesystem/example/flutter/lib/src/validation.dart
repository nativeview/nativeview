import 'dart:convert';

import 'package:nativeview_filesystem_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Bounded sandbox write cap (64 KiB) for interactive showcase writes.
const int kSandboxMaxWriteBytes = 64 * 1024;

/// Human-readable label for a [StandardPathKind].
String standardPathKindLabel(StandardPathKind kind) => switch (kind) {
      StandardPathKind.data => 'Data',
      StandardPathKind.cache => 'Cache',
      StandardPathKind.config => 'Config',
      StandardPathKind.temp => 'Temp',
      StandardPathKind.documents => 'Documents',
      StandardPathKind.downloads => 'Downloads',
    };

/// Formats [DirectException] and unexpected errors for display in the status banner.
String formatFilesystemError(Object error) {
  if (error is DirectException) {
    return 'Error (${error.statusCode}): ${error.message}';
  }
  return error.toString();
}

/// Validates a relative path scoped to the isolated showcase sandbox.
String? validateWorkspaceRelativePath(String rawPath) {
  if (rawPath.isEmpty) {
    return 'Path must not be empty.';
  }
  if (rawPath.contains('\u0000')) {
    return 'Path must not contain embedded NUL bytes.';
  }
  final trimmed = rawPath.trim();
  if (trimmed.isEmpty) {
    return 'Path must contain visible characters.';
  }
  if (trimmed.startsWith('/') || trimmed.startsWith(r'\')) {
    return 'Sandbox path must be relative, not absolute.';
  }
  if (trimmed.contains(r'\')) {
    return "Sandbox path must use '/' separators.";
  }
  for (final segment in trimmed.split('/')) {
    if (segment.isEmpty || segment == '.' || segment == '..') {
      return "Sandbox path must not contain empty, '.', or '..' traversal segments.";
    }
  }
  return null;
}

/// Validates a UTF-8 text payload written into the showcase sandbox.
String? validateWorkspacePayload(String content) {
  if (content.contains('\u0000')) {
    return 'Text payload must not contain embedded NUL bytes.';
  }
  final byteLength = utf8.encode(content).length;
  if (byteLength > kSandboxMaxWriteBytes) {
    return 'Payload exceeds sandbox cap of $kSandboxMaxWriteBytes bytes (got $byteLength bytes).';
  }
  return null;
}

/// Normalizes a file extension (`*.png`, `.md`, `txt`) matching `nv_fs_c_sanitize_extension`.
String? sanitizeFilterExtension(String raw) {
  var s = raw.trim();
  if (s.isEmpty) return null;
  if (s.startsWith('*.')) {
    s = s.substring(2);
  }
  while (s.startsWith('.')) {
    s = s.substring(1);
  }
  if (s.isEmpty) return null;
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

/// Validates a [FileFilter] against naming and extension rules.
List<String> validateFileFilter(FileFilter filter) {
  final errors = <String>[];
  if (filter.name.trim().isEmpty) {
    errors.add('Filter name must not be empty.');
  }
  if (filter.name.contains('\u0000')) {
    errors.add('Filter name must not contain embedded NUL bytes.');
  }
  if (filter.extensions.isEmpty) {
    errors.add("Filter '${filter.name}' must list at least one extension.");
    return errors;
  }
  for (final rawExt in filter.extensions) {
    if (rawExt.contains('\u0000')) {
      errors.add('Extension filter must not contain embedded NUL bytes.');
      continue;
    }
    final trimmed = rawExt.trim();
    if (trimmed == '*' || trimmed == '*.*') {
      continue;
    }
    if (sanitizeFilterExtension(rawExt) == null) {
      errors.add("Invalid extension filter '$rawExt'.");
    }
  }
  return errors;
}

/// Validates optional picker dialog metadata strings for embedded NUL bytes and separators.
List<String> validatePickerStrings({
  String? title,
  String? initialDir,
  String? defaultName,
}) {
  final errors = <String>[];
  if (title != null && title.contains('\u0000')) {
    errors.add('Dialog title must not contain embedded NUL bytes.');
  }
  if (initialDir != null && initialDir.contains('\u0000')) {
    errors.add('Initial directory must not contain embedded NUL bytes.');
  }
  if (defaultName != null) {
    if (defaultName.contains('\u0000')) {
      errors.add('Default filename must not contain embedded NUL bytes.');
    }
    if (defaultName.contains('/') || defaultName.contains(r'\')) {
      errors.add('Default filename must not contain path separators.');
    }
  }
  return errors;
}

/// Structured validation probes demonstrated in the Flutter showcase UI.
enum FilesystemValidationProbe {
  nulBytePath('probe-nul-path', 'NUL Byte Path'),
  pathTraversal('probe-traversal', 'Path Traversal'),
  emptyPath('probe-empty-path', 'Empty Path'),
  invalidExtensionFilter('probe-bad-filter', 'Invalid Filter Ext'),
  oversizedPayload('probe-oversized', 'Over-Cap Payload');

  const FilesystemValidationProbe(this.keyName, this.label);

  final String keyName;
  final String label;
}
