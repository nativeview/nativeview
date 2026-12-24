/// Native `dart:io` + POSIX `access(2)` file I/O, RFC 8089 URI parsing, and error mapping
/// helpers for [DartFilesystemHost].
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:nativeview_host/ffi.dart' show HybridArena;
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart' show normalizeDirectoryPath;
import 'filesystem_hybrid.generated.dart';

/// Maps a `dart:io` [FileSystemException] onto the closest Direct-FFI [ModStatus].
ModStatus mapFileSystemExceptionStatus(FileSystemException error) {
  final code = error.osError?.errorCode;
  // POSIX ENOENT (2) / Windows ERROR_FILE_NOT_FOUND (2) / ERROR_PATH_NOT_FOUND (3).
  if (code == 2 || (Platform.isWindows && code == 3)) {
    return ModStatus.notFound;
  }
  // POSIX EPERM (1) / EACCES (13) / Windows ERROR_ACCESS_DENIED (5).
  // Note: POSIX errno 5 is EIO, not permission denied.
  if (code == 1 || code == 13 || (Platform.isWindows && code == 5)) {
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

void requireNonEmptyPath(String path) {
  if (path.isEmpty || path.contains('\u0000')) {
    throw DirectException(ModStatus.invalidArg.code, 'filesystem path must be non-empty without NUL');
  }
}

bool _isRfc3986Scheme(String scheme) {
  if (scheme.isEmpty) return false;
  if (Platform.isWindows && scheme.length == 1) return false;
  final first = scheme.codeUnitAt(0);
  if (!((first >= 0x41 && first <= 0x5A) || (first >= 0x61 && first <= 0x7A))) {
    return false;
  }
  for (var i = 1; i < scheme.length; i++) {
    final c = scheme.codeUnitAt(i);
    final ok = (c >= 0x41 && c <= 0x5A) ||
        (c >= 0x61 && c <= 0x7A) ||
        (c >= 0x30 && c <= 0x39) ||
        c == 0x2B || // '+'
        c == 0x2D || // '-'
        c == 0x2E; // '.'
    if (!ok) return false;
  }
  return true;
}

int _hexDigit(int codeUnit) {
  if (codeUnit >= 0x30 && codeUnit <= 0x39) return codeUnit - 0x30;
  if (codeUnit >= 0x61 && codeUnit <= 0x66) return codeUnit - 0x61 + 10;
  if (codeUnit >= 0x41 && codeUnit <= 0x46) return codeUnit - 0x41 + 10;
  return -1;
}

String _strictPercentDecode(String input) {
  final out = <int>[];
  var i = 0;
  while (i < input.length) {
    final cu = input.codeUnitAt(i);
    if (cu == 0x25) {
      // '%'
      if (i + 2 >= input.length) {
        throw DirectException(ModStatus.invalidArg.code, 'truncated percent-escape in file URI');
      }
      final hi = _hexDigit(input.codeUnitAt(i + 1));
      final lo = _hexDigit(input.codeUnitAt(i + 2));
      if (hi < 0 || lo < 0) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid percent-escape in file URI');
      }
      final byte = (hi << 4) | lo;
      if (byte == 0) {
        throw DirectException(ModStatus.invalidArg.code, 'NUL byte in file URI');
      }
      out.add(byte);
      i += 3;
      continue;
    }
    if (cu == 0) {
      throw DirectException(ModStatus.invalidArg.code, 'NUL byte in file URI');
    }
    if (cu < 0x80) {
      out.add(cu);
      i += 1;
    } else {
      final ch = (cu >= 0xD800 && cu <= 0xDBFF && i + 1 < input.length)
          ? input.substring(i, i + 2)
          : input.substring(i, i + 1);
      out.addAll(utf8.encode(ch));
      i += ch.length;
    }
  }
  try {
    return utf8.decode(out, allowMalformed: false);
  } on FormatException {
    throw DirectException(ModStatus.invalidArg.code, 'invalid UTF-8 in file URI');
  }
}

/// Normalizes a raw path or RFC 8089 `file://` URI into an OS path string.
String normalizeUriToPath(String uri) {
  requireNonEmptyPath(uri);
  final sep = uri.indexOf('://');
  if (sep > 0 && _isRfc3986Scheme(uri.substring(0, sep))) {
    final scheme = uri.substring(0, sep);
    if (scheme.toLowerCase() != 'file') {
      throw DirectException(ModStatus.unsupported.code, 'unsupported URI scheme: $uri');
    }
    final rest = uri.substring(sep + 3);
    final slash = rest.indexOf('/');
    if (slash < 0) {
      throw DirectException(ModStatus.invalidArg.code, 'file URI missing path');
    }
    final authority = rest.substring(0, slash);
    final pathPart = rest.substring(slash);
    if (authority.isNotEmpty && authority.toLowerCase() != 'localhost') {
      if (Platform.isWindows) {
        final decHost = _strictPercentDecode(authority);
        if (decHost.isEmpty || decHost.contains('/') || decHost.contains('\\')) {
          throw DirectException(ModStatus.invalidArg.code, 'invalid file URI host');
        }
        final decPath = _strictPercentDecode(pathPart);
        requireNonEmptyPath(decPath);
        return '\\\\$decHost${decPath.replaceAll('/', '\\')}';
      }
      throw DirectException(ModStatus.invalidArg.code, 'non-local file URI authority: $authority');
    }
    var decoded = _strictPercentDecode(pathPart);
    if (Platform.isWindows &&
        decoded.length >= 3 &&
        decoded.codeUnitAt(0) == 0x2F &&
        decoded.codeUnitAt(2) == 0x3A) {
      final drive = decoded.codeUnitAt(1);
      if ((drive >= 0x41 && drive <= 0x5A) || (drive >= 0x61 && drive <= 0x7A)) {
        decoded = decoded.substring(1);
      }
    }
    requireNonEmptyPath(decoded);
    return decoded;
  }
  return uri;
}

typedef _PosixAccessNative = ffi.Int32 Function(ffi.Pointer<ffi.Uint8>, ffi.Int32);
typedef _PosixAccessDart = int Function(ffi.Pointer<ffi.Uint8>, int);

_PosixAccessDart? _cachedPosixAccess;
bool _posixAccessResolved = false;

_PosixAccessDart? _resolvePosixAccess() {
  if (_posixAccessResolved) return _cachedPosixAccess;
  _posixAccessResolved = true;
  if (Platform.isWindows) return null;
  try {
    _cachedPosixAccess =
        ffi.DynamicLibrary.process().lookupFunction<_PosixAccessNative, _PosixAccessDart>('access');
  } on Object {
    _cachedPosixAccess = null;
  }
  return _cachedPosixAccess;
}

/// Checks OS access permissions on [path] for [mode] without creating files (`O_CREAT`).
Future<GrantState> checkPathGrantAsync(String path, AccessMode mode) async {
  final posixAccess = _resolvePosixAccess();
  if (posixAccess != null) {
    final encoded = utf8.encode(path);
    const int rOk = 4;
    const int wOk = 2;
    final amode = mode == AccessMode.read ? rOk : (rOk | wOk);
    final ok = HybridArena.using<bool>((arena) {
      final buf = arena.allocBytes(encoded.length + 1, align: 1);
      final view = buf.asTypedList(encoded.length + 1);
      view.setRange(0, encoded.length, encoded);
      view[encoded.length] = 0;
      return posixAccess(buf, amode) == 0;
    });
    return ok ? GrantState.granted : GrantState.denied;
  }

  // Windows / non-POSIX fallback: never use `FileMode.append` (`O_CREAT`).
  final type = await FileSystemEntity.type(path);
  if (type == FileSystemEntityType.notFound) {
    return GrantState.denied;
  }
  if (type == FileSystemEntityType.directory) {
    try {
      await Directory(path).list(followLinks: false).take(1).drain<void>();
      if (mode == AccessMode.read) return GrantState.granted;
      final stat = await FileStat.stat(path);
      return (stat.mode & 0x80) != 0 ? GrantState.granted : GrantState.denied;
    } on FileSystemException {
      return GrantState.denied;
    }
  }
  try {
    final raf = await File(path).open(mode: FileMode.read);
    await raf.close();
    if (mode == AccessMode.read) return GrantState.granted;
    final stat = await FileStat.stat(path);
    return (stat.mode & 0x80) != 0 ? GrantState.granted : GrantState.denied;
  } on FileSystemException {
    return GrantState.denied;
  }
}
