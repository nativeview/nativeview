/// Register a font both with the NativeView OS host and Flutter's FontLoader.
library;

import 'package:flutter/services.dart';
import 'package:nativeview_fonts_dart/web.dart';
export 'package:nativeview_fonts_dart/web.dart';

Future<RegisteredFont> registerFlutterFont(
  FontsClient client,
  String family,
  Uint8List bytes,
) async {
  final registered = await client.registerBytes(family, bytes);
  final loader = FontLoader(registered.family);
  loader.addFont(Future.value(ByteData.sublistView(bytes)));
  await loader.load();
  return registered;
}
