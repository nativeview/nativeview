import 'package:clipboard_showcase_flutter/main.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_host/nativeview_host.dart';

Future<void> _scrollAndTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  const methodChannel = MethodChannel(nvClipboardFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, null);
  });

  testWidgets('exercises plain text, rich text, PNG, file lists, format inspection, and clear', (
    tester,
  ) async {
    final adapter = InMemoryClipboardAdapter();
    final controller = ClipboardShowcaseController(adapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(ClipboardShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // 1. Plain text preset write + read + format presence.
    await _scrollAndTap(tester, find.byKey(const Key('preset-text-unicode')));
    expect(find.text('hasText: Yes'), findsOneWidget);
    expect(find.text('Plain: Yes'), findsOneWidget);
    expect(find.text('HTML: No'), findsOneWidget);
    expect(find.text('PNG: No'), findsOneWidget);
    expect(find.text('Files: No'), findsOneWidget);

    await _scrollAndTap(tester, find.byKey(const Key('btn-read-text')));
    expect(find.text('Plain: Café naïve résumé — 日本語'), findsOneWidget);

    // 2. Rich text (Plain + HTML + RTF) preset write + read + format presence.
    await _scrollAndTap(tester, find.byKey(const Key('preset-rich-full')));
    await _scrollAndTap(tester, find.byKey(const Key('btn-read-rich')));
    expect(find.text('Plain: Yes'), findsOneWidget);
    expect(find.text('HTML: Yes'), findsOneWidget);
    expect(find.text('RTF: Yes'), findsOneWidget);
    expect(find.text('HTML: <h2>Release Notes v0.1</h2><p>Direct-FFI Clipboard</p>'), findsOneWidget);
    expect(find.text(r'RTF: {\rtf1\ansi Release Notes v0.1}'), findsOneWidget);

    // 3. PNG write + read + format presence.
    final expectedPng = makeSamplePngBytes();
    await _scrollAndTap(tester, find.byKey(const Key('btn-write-png')));
    await _scrollAndTap(tester, find.byKey(const Key('btn-read-png')));
    expect(find.text('${expectedPng.length} bytes (PNG header ok)'), findsOneWidget);
    expect(adapter.hasFormatSync(ClipboardFormat.imagePng), isTrue);
    expect(adapter.hasFormatSync(ClipboardFormat.plainText), isFalse);

    // 4. File list preset write + read + format presence.
    await _scrollAndTap(tester, find.byKey(const Key('preset-files-docs')));
    await _scrollAndTap(tester, find.byKey(const Key('btn-read-files')));
    expect(adapter.hasFormatSync(ClipboardFormat.fileList), isTrue);
    expect(adapter.hasFormatSync(ClipboardFormat.imagePng), isFalse);
    expect(find.text('Files: /tmp/hello world.txt, /tmp/café/notes.md'), findsOneWidget);

    // 5. Clear resets all formats and readouts cleanly.
    await tester.tap(find.byKey(const Key('btn-clear')));
    await tester.pumpAndSettle();
    expect(adapter.hasTextSync(), isFalse);
    for (final fmt in ClipboardFormat.values) {
      expect(adapter.hasFormatSync(fmt), isFalse);
    }
    expect(find.text('Plain: <empty>'), findsOneWidget);
    expect(find.text('Files: <empty>'), findsOneWidget);
  });

  testWidgets('surfaces NvClipboardPolicy validation errors without corrupting prior state', (
    tester,
  ) async {
    final adapter = InMemoryClipboardAdapter(initialText: 'safe-before-probes');
    final controller = ClipboardShowcaseController(adapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(ClipboardShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    final expectedCode = 'Error (${ModStatus.invalidArg.code}):';
    for (final probe in ClipboardValidationProbe.values) {
      await _scrollAndTap(tester, find.byKey(Key(probe.keyName)));
      expect(controller.lastError, isNotNull, reason: 'Expected error for ${probe.name}');
      expect(
        controller.lastError,
        contains(expectedCode),
        reason: 'Expected invalidArg code for ${probe.name}, got ${controller.lastError}',
      );
    }

    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);

    // Prior state must remain intact.
    expect(adapter.readTextSync(), 'safe-before-probes');
  });

  testWidgets('exercises FlutterClipboardAdapter over mocked MethodChannel', (tester) async {
    String? storedText;
    RichClipboardPayload? storedRich;
    Uint8List? storedPng;
    List<String>? storedFiles;
    final methodCalls = <String>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      methodCalls.add(call.method);
      final args = call.arguments as Map<Object?, Object?>?;
      switch (call.method) {
        case 'hasText':
          return storedText != null && storedText!.isNotEmpty;
        case 'hasFormat':
          final fmt = args?['format'] as String?;
          return switch (fmt) {
            'plainText' => storedText != null && storedText!.isNotEmpty,
            'html' => storedRich?.html != null && storedRich!.html!.isNotEmpty,
            'rtf' => storedRich?.rtf != null && storedRich!.rtf!.isNotEmpty,
            'imagePng' => storedPng != null && storedPng!.isNotEmpty,
            'fileList' => storedFiles != null && storedFiles!.isNotEmpty,
            _ => false,
          };
        case 'writeText':
          storedText = args?['text'] as String?;
          storedRich = null;
          storedPng = null;
          storedFiles = null;
          return null;
        case 'readText':
          return storedText;
        case 'writeRich':
          storedRich = RichClipboardPayload(
            plainText: args?['plainText'] as String?,
            html: args?['html'] as String?,
            rtf: args?['rtf'] as String?,
          );
          storedText = storedRich?.plainText;
          storedPng = null;
          storedFiles = null;
          return null;
        case 'readRich':
          if (storedRich == null) return null;
          return <String, Object?>{
            'plainText': storedRich!.plainText,
            'html': storedRich!.html,
            'rtf': storedRich!.rtf,
          };
        case 'writeImagePng':
          storedPng = args?['png'] as Uint8List?;
          storedText = null;
          storedRich = null;
          storedFiles = null;
          return null;
        case 'readImagePng':
          return storedPng;
        case 'writeFiles':
          storedFiles = (args?['paths'] as List<Object?>?)?.cast<String>();
          storedText = null;
          storedRich = null;
          storedPng = null;
          return null;
        case 'readFiles':
          return storedFiles;
        case 'clear':
          storedText = null;
          storedRich = null;
          storedPng = null;
          storedFiles = null;
          return null;
        default:
          throw MissingPluginException('unknown ${call.method}');
      }
    });

    final adapter = FlutterClipboardAdapter();
    final controller = ClipboardShowcaseController(adapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(ClipboardShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // initState triggers an initial async probe over the MethodChannel.
    expect(methodCalls, contains('hasText'));
    expect(methodCalls, contains('hasFormat'));
    expect(controller.lastError, isNull);

    methodCalls.clear();
    await _scrollAndTap(tester, find.byKey(const Key('preset-text-hello')));
    expect(storedText, 'Hello, Native View! 🚀');
    expect(methodCalls, containsAll(<String>['writeText', 'hasText', 'hasFormat']));
    expect(controller.hasText, isTrue);
    expect(controller.formats[ClipboardFormat.plainText], isTrue);

    await _scrollAndTap(tester, find.byKey(const Key('btn-write-png')));
    expect(storedPng, makeSamplePngBytes());
    expect(controller.formats[ClipboardFormat.imagePng], isTrue);

    await tester.tap(find.byKey(const Key('btn-clear')));
    await tester.pumpAndSettle();
    expect(storedPng, isNull);
    expect(controller.formats[ClipboardFormat.imagePng], isFalse);
  });

  testWidgets('probeFormats surfaces unsupported errors instead of swallowing them', (tester) async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      if (call.method == 'hasText') {
        return false;
      }
      if (call.method == 'hasFormat') {
        throw PlatformException(
          code: 'NV_${ModStatus.unsupported.code}',
          message: 'rich format unsupported on this host',
        );
      }
      return null;
    });

    final controller = ClipboardShowcaseController(adapter: FlutterClipboardAdapter());
    addTearDown(controller.dispose);

    await tester.pumpWidget(ClipboardShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    expect(controller.lastError, contains('Error (${ModStatus.unsupported.code}):'));
    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
  });
}
