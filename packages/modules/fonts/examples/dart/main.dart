import 'package:nativeview_fonts_dart/web.dart';

Future<RegisteredFont> registerBrandFont(String path) async {
  // #region register
  final font = await FontsClient().registerFile('Brand Sans', path);
  // #endregion register
  return font;
}
