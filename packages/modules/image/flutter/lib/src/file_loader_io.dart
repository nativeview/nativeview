import 'dart:io';
import 'dart:typed_data';

/// Reads local `file://` bytes on VM/desktop/mobile hosts (`null` when missing or empty).
Future<Uint8List?> readLocalFileBytes(String uri) async {
  File? file;
  try {
    final parsed = Uri.parse(uri);
    if (parsed.isScheme('file')) {
      file = File.fromUri(parsed);
    }
  } catch (_) {
    // Fallback below for unescaped spaces.
  }
  file ??= File(Uri.decodeFull(uri.substring(7)));
  if (!await file.exists()) return null;
  final bytes = await file.readAsBytes();
  return bytes.isEmpty ? null : bytes;
}
