import 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';

/// Demonstrates calling [ClipboardClient] from Dart using an in-process [DartClipboardHost]
/// (zero FFI hop). On Flutter desktop/mobile, pass your platform adapter or [NvRuntimeRouterTransport].
Future<void> main() async {
  // #region quickstart
  final host = DartClipboardHost(adapter: InMemoryClipboardAdapter());
  final clipboard = host.toClient();

  clipboard.writeText('Hello from Dart ClipboardClient');
  assert(clipboard.hasText());
  assert(clipboard.readText() == 'Hello from Dart ClipboardClient');

  await clipboard.writeTextAsync('Hello async from Dart');
  final asyncText = await clipboard.readTextAsync();
  assert(asyncText == 'Hello async from Dart');

  const rich = RichClipboardPayload(
    plainText: 'Native View',
    html: '<strong>Native View</strong>',
    rtf: null,
  );
  clipboard.writeRich(rich);
  assert(clipboard.hasFormat(ClipboardFormat.html));
  assert(clipboard.readRich()?.html == '<strong>Native View</strong>');

  clipboard.clear();
  // #endregion quickstart
  print('Dart ClipboardClient example passed: $asyncText');
}
