import 'dart:convert';
import 'dart:typed_data';

/// Outcome of [NvAssetPath.decodeRelative].
enum NvAssetPathStatus { ok, invalidUri, invalidEncoding, pathTraversal }

/// A decoded relative asset path ([NvAssetPathStatus.ok]) or the policy violation.
typedef NvAssetPathResult = ({NvAssetPathStatus status, String? path});

/// Dart mirror of the `asset://<rel>` policy of `nativeview_resources`
/// (`decode_relative_asset_path`, `DEFAULT_MAX_ASSET_BYTES`) and of
/// `packages/modules/assets/cxx/include/nv/assets/nv_asset_path.h`, so a Flutter asset lookup
/// accepts exactly the paths every other platform accepts. Parity is enforced by replaying
/// `packages/modules/assets/tests/fixtures/relative_paths.tsv`.
abstract final class NvAssetPath {
  /// Mirrors `nativeview_resources::DEFAULT_MAX_ASSET_BYTES` (32 MiB).
  static const int maxBytes = 32 * 1024 * 1024;

  /// Asset-bundle directory `asset://<rel>` resolves under (`assets/<rel>`, as on the web).
  static const String bundleDir = 'assets/';

  static const String _scheme = 'asset://';

  /// `nativeview_resources::is_uri_ascii_space`: exactly space, \t, \n, \v, \f, \r.
  static bool _isSpace(int c) => c == 0x20 || (c >= 0x09 && c <= 0x0D);

  /// `nativeview_resources::strip_uri_scheme(uri, "asset://")`: the percent-encoded payload after
  /// trimming exactly ASCII space, \t, \n, \v, \f, \r (never Unicode spaces), scheme
  /// case-insensitive; else `null`.
  static String? stripScheme(String uri) {
    var start = 0;
    var end = uri.length;
    while (start < end && _isSpace(uri.codeUnitAt(start))) {
      start++;
    }
    while (end > start && _isSpace(uri.codeUnitAt(end - 1))) {
      end--;
    }
    if (end - start < _scheme.length) return null;
    if (uri.substring(start, start + _scheme.length).toLowerCase() != _scheme) return null;
    return uri.substring(start + _scheme.length, end);
  }

  static int _hex(int c) {
    if (c >= 0x30 && c <= 0x39) return c - 0x30;
    if (c >= 0x61 && c <= 0x66) return c - 0x61 + 10;
    if (c >= 0x41 && c <= 0x46) return c - 0x41 + 10;
    return -1;
  }

  static NvAssetPathResult _fail(NvAssetPathStatus status) => (status: status, path: null);

  static bool _ieq3(String s, String lower) => s.substring(0, 3).toLowerCase() == lower;

  /// `nativeview_resources::is_windows_device_name`: CON, PRN, AUX, NUL, COM0-9, LPT0-9, COM/LPT
  /// ¹²³ (ASCII case-insensitive), judged on the stem before the first `.` minus trailing spaces.
  static bool isWindowsDeviceName(String segment) {
    final dot = segment.indexOf('.');
    var n = dot < 0 ? segment.length : dot;
    while (n > 0 && segment.codeUnitAt(n - 1) == 0x20) {
      n--;
    }
    if (n < 3) return false;
    final stem = segment.substring(0, n);
    if (n == 3) return const <String>['con', 'prn', 'aux', 'nul'].any((d) => _ieq3(stem, d));
    if (n != 4 || !(_ieq3(stem, 'com') || _ieq3(stem, 'lpt'))) return false;
    final t = stem.codeUnitAt(3);
    return (t >= 0x30 && t <= 0x39) || t == 0xB9 || t == 0xB2 || t == 0xB3;
  }

  /// Percent-decodes then validates [rel] exactly like `decode_relative_asset_path`.
  static NvAssetPathResult decodeRelative(String rel) {
    final raw = utf8.encode(rel);
    final out = Uint8List(raw.length);
    var n = 0;
    for (var i = 0; i < raw.length;) {
      int b;
      if (raw[i] == 0x25) {
        if (raw.length - i < 3) return _fail(NvAssetPathStatus.invalidUri);
        final h = _hex(raw[i + 1]);
        final l = _hex(raw[i + 2]);
        if (h < 0 || l < 0) return _fail(NvAssetPathStatus.invalidUri);
        b = (h << 4) | l;
        i += 3;
      } else {
        b = raw[i++];
      }
      if (b == 0) return _fail(NvAssetPathStatus.pathTraversal);
      out[n++] = b;
    }
    final String path;
    try {
      path = const Utf8Decoder().convert(out, 0, n);
    } on FormatException {
      return _fail(NvAssetPathStatus.invalidEncoding);
    }
    if (path.isEmpty) return _fail(NvAssetPathStatus.invalidUri);
    if (path.startsWith('/') || path.contains(r'\') || path.contains(':')) {
      return _fail(NvAssetPathStatus.pathTraversal);
    }
    for (final seg in path.split('/')) {
      if (seg.isEmpty) return _fail(NvAssetPathStatus.invalidUri);
      if (seg == '.' || seg == '..' || isWindowsDeviceName(seg)) return _fail(NvAssetPathStatus.pathTraversal);
    }
    return (status: NvAssetPathStatus.ok, path: path);
  }
}
