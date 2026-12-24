import 'dart:typed_data';

Uint8List defaultCompileSvgMarkup(String markup) {
  throw UnsupportedError(
    'NvSvg.markup requires an explicit `compileMarkup` callback on web/non-FFI platforms.',
  );
}
