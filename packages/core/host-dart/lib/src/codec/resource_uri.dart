/// Which URI and asset strings a host may load (Rust `nativeview_codec::resource_uri_allowed`; the
/// shared flat record vectors prove both equal).
library;

import 'dart:typed_data';

/// Whether the valid UTF-8 `b[start ..< end]` is a URI or asset path that cannot run script or
/// escape a CSS string: not blank, no control characters, `)`, quotes, `\` or `</`, no Unicode
/// white space in front of the scheme, and not `javascript:`, `vbscript:`, `data:text/html` or
/// `data:application/xhtml`.
bool resourceUriAllowed(Uint8List b, int start, int end) {
  for (var i = start; i < end; i++) {
    final c = b[i];
    if (c < 0x20 || c == 0x7F || c == 0x29 || c == 0x22 || c == 0x27 || c == 0x5C) {
      return false;
    }
    if (c == 0x3C && i + 1 < end && b[i + 1] == 0x2F) {
      return false;
    }
  }
  final at = _skipSpaces(b, start, end);
  if (at == end || _startsWithUnicodeSpace(b, at, end)) {
    return false;
  }
  if (_startsWith(b, at, end, 'javascript:') || _startsWith(b, at, end, 'vbscript:')) {
    return false;
  }
  if (!_startsWith(b, at, end, 'data:')) {
    return true;
  }
  final mime = _skipSpaces(b, at + 5, end);
  return !_startsWith(b, mime, end, 'text/html') && !_startsWith(b, mime, end, 'application/xhtml');
}

int _skipSpaces(Uint8List b, int at, int end) {
  var i = at;
  while (i < end && b[i] == 0x20) {
    i++;
  }
  return i;
}

/// ASCII case-insensitive; [prefix] is lower case.
bool _startsWith(Uint8List b, int at, int end, String prefix) {
  if (end - at < prefix.length) {
    return false;
  }
  for (var i = 0; i < prefix.length; i++) {
    final c = b[at + i];
    if ((c >= 0x41 && c <= 0x5A ? c + 0x20 : c) != prefix.codeUnitAt(i)) {
      return false;
    }
  }
  return true;
}

/// U+FEFF or non-ASCII white space, which other parsers strip before they look at the scheme.
bool _startsWithUnicodeSpace(Uint8List b, int at, int end) {
  final b1 = at + 1 < end ? b[at + 1] : 0;
  final b2 = at + 2 < end ? b[at + 2] : 0;
  return switch (b[at]) {
    0xC2 => b1 == 0x85 || b1 == 0xA0,
    0xE1 => b1 == 0x9A && b2 == 0x80,
    0xE2 => (b1 == 0x80 && ((b2 >= 0x80 && b2 <= 0x8A) || b2 == 0xA8 || b2 == 0xA9 || b2 == 0xAF)) ||
        (b1 == 0x81 && b2 == 0x9F),
    0xE3 => b1 == 0x80 && b2 == 0x80,
    0xEF => b1 == 0xBB && b2 == 0xBF,
    _ => false,
  };
}
