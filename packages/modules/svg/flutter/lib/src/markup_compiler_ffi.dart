import 'dart:typed_data';

import 'package:nativeview_svg_dart/ffi.dart';

Uint8List defaultCompileSvgMarkup(String markup) {
  final client = SvgClient();
  try {
    return client.parseMarkup(markup);
  } finally {
    client.dispose();
  }
}
