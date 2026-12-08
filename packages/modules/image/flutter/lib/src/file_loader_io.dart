import 'dart:io';
import 'dart:typed_data';

/// Reads local `file://` bytes on VM/desktop/mobile hosts (`null` when missing, empty, or invalid).
Future<Uint8List?> readLocalFileBytes(String uri) async {
  if (uri.length <= 7 || uri.substring(0, 7).toLowerCase() != 'file://') {
    return null;
  }
  File? file;
  try {
    final parsed = Uri.parse(uri);
    if (parsed.isScheme('file')) {
      file = File.fromUri(parsed);
    }
  } catch (_) {
    // Fallback below for unescaped spaces.
  }
  try {
    file ??= File(Uri.decodeFull(uri.substring(7)));
    if (!await file.exists()) return null;
    final bytes = await file.readAsBytes();
    return bytes.isEmpty ? null : bytes;
  } catch (_) {
    return null;
  }
}
