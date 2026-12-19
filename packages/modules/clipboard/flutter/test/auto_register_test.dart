import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_host/nativeview_host.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  tearDown(NvServiceRegistry.restoreDefaults);

  test('NvClipboardFlutterPlugin auto-registers zero-arg ClipboardClient()', () async {
    String? stored;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (MethodCall call) async {
        if (call.method == 'Clipboard.setData') {
          stored = (call.arguments as Map<Object?, Object?>)['text'] as String?;
          return null;
        }
        if (call.method == 'Clipboard.getData') {
          return stored == null ? null : <String, Object?>{'text': stored};
        }
        if (call.method == 'Clipboard.hasStrings') {
          return <String, Object?>{'value': stored != null && stored!.isNotEmpty};
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null);
    });

    NvClipboardFlutterPlugin.registerWith();
    final client = ClipboardClient();
    await client.writeTextAsync('nv-flutter-autoregister-ok');
    expect(await client.readTextAsync(), 'nv-flutter-autoregister-ok');

    // Unconfigured error parity: ModStatus.unsupported (-2) with actionable package hint.
    NvServiceRegistry.clear();
    final unconfigured = ClipboardClient();
    expect(
      () => unconfigured.hasText(),
      throwsA(
        isA<DirectException>()
            .having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)
            .having((e) => e.message, 'message', contains('nativeview_clipboard_flutter')),
      ),
    );
  });
}
