import 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';

/// Demonstrates calling [ClipboardClient] from Dart using an in-process [DartClipboardHost]
/// (zero FFI hop). On Flutter desktop/mobile, pass your platform adapter or [NvRuntimeRouterTransport].
Future<void> main() async {
  // Register an in-memory provider for standalone execution; Flutter apps register the platform provider at startup.
  InMemoryClipboardAdapter().registerDefault();

  // #region quickstart
  final clipboard = ClipboardClient();

  clipboard.writeText('Hello from Dart');
  final hasText = clipboard.hasText();
  final text = clipboard.readText();

  await clipboard.writeTextAsync('Hello async');
  final asyncText = await clipboard.readTextAsync();

  const rich = RichClipboardPayload(
    plainText: 'Native View',
    html: '<strong>Native View</strong>',
  );
  clipboard.writeRich(rich);
  final hasHtml = clipboard.hasFormat(ClipboardFormat.html);
  final readRich = clipboard.readRich();
  // #endregion quickstart

  assert(hasText);
  assert(text == 'Hello from Dart');
  assert(asyncText == 'Hello async');
  assert(hasHtml);
  assert(readRich?.html == '<strong>Native View</strong>');
  clipboard.clear();
  print('Dart ClipboardClient example passed: $asyncText');
}
