import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_standard_flutter/src/adapters/clipboard.dart';

Uint8List _samplePng([int tag = 1]) => Uint8List.fromList(<int>[
      ...NvClipboardPolicy.clipboardPngSignature,
      0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
      0x00, 0x00, 0x00, tag, 0x00, 0x00, 0x00, 0x01,
    ]);

Matcher _throwsStatus(ModStatus status) =>
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', status.code));

void main() {
  testWidgets('FlutterClipboardAdapter real MissingPluginException fallback avoids double-probe', (tester) async {
    const pluginChannel = MethodChannel(nvClipboardFlutterChannelName);
    String? osText = 'initial-os';
    var pluginCalls = 0;

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      pluginCalls++;
      throw MissingPluginException('not registered: ${call.method}');
    });

    void installDefaultHandler() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          switch (call.method) {
            case 'Clipboard.getData':
              return osText == null ? null : <String, Object?>{'text': osText};
            case 'Clipboard.setData':
              osText = (call.arguments as Map<Object?, Object?>)['text'] as String?;
              return null;
            default:
              return null;
          }
        },
      );
    }

    installDefaultHandler();
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, null);
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null);
    });

    final clip = FlutterClipboardAdapter();
    expect(clip.readTextSync, _throwsStatus(ModStatus.unsupported));
    expect(clip.hasTextSync, _throwsStatus(ModStatus.unsupported));

    // hasTextAsync & hasFormatAsync(plainText) probe the unavailable channel ONCE (no double-probe).
    pluginCalls = 0;
    expect(await clip.hasTextAsync(), isTrue);
    expect(pluginCalls, 1);

    pluginCalls = 0;
    expect(await clip.hasFormatAsync(ClipboardFormat.plainText), isTrue);
    expect(pluginCalls, 1);
    expect(clip.readTextSync(), 'initial-os');

    // writeTextAsync awaits setData, updates mirror, and rejects embedded NUL.
    await clip.writeTextAsync('async-written-🚀');
    expect(osText, 'async-written-🚀');
    expect(clip.readTextSync(), 'async-written-🚀');
    await expectLater(clip.writeTextAsync('bad\u0000nul'), _throwsStatus(ModStatus.invalidArg));

    // PlatformException -> IoError and invalidates stale pre-write cache.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (_) async => throw PlatformException(code: 'DENIED', message: 'os denied'),
    );
    await expectLater(clip.writeTextAsync('blocked'), _throwsStatus(ModStatus.ioError));
    expect(clip.readTextSync, _throwsStatus(ModStatus.unsupported));

    // Stale async write must not overwrite a newer sync mutation.
    final slowWrite = Completer<void>();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          final txt = (call.arguments as Map<Object?, Object?>)['text'] as String?;
          if (txt == 'slow-old') {
            await slowWrite.future;
          }
          osText = txt;
        }
        return null;
      },
    );
    final pendingOld = clip.writeTextAsync('slow-old');
    clip.writeTextSync('fast-new');
    slowWrite.complete();
    await pendingOld;
    await clip.flushPending();
    expect(clip.readTextSync(), 'fast-new');

    installDefaultHandler();
    clip.clearSync();
    await clip.flushPending();
    expect(clip.hasTextSync(), isFalse);
    expect(await clip.readTextAsync(), isNull);

    // Without native plugin, ImagePng, FileList, and non-text hasFormatAsync fail honestly with Unsupported.
    await expectLater(clip.readImagePngAsync(), _throwsStatus(ModStatus.unsupported));
    await expectLater(clip.writeImagePngAsync(_samplePng()), _throwsStatus(ModStatus.unsupported));
    await expectLater(clip.readFilesAsync(), _throwsStatus(ModStatus.unsupported));
    await expectLater(clip.writeFilesAsync(<String>['/tmp/a.txt']), _throwsStatus(ModStatus.unsupported));
    await expectLater(clip.hasFormatAsync(ClipboardFormat.imagePng), _throwsStatus(ModStatus.unsupported));
  });

  testWidgets('FlutterClipboardAdapter drives io.github.nativeview.clipboard/flutter and enforces per-slot priming',
      (tester) async {
    const pluginChannel = MethodChannel(nvClipboardFlutterChannelName);
    String? plain = 'seeded-plain';
    String? html = '<b>seeded-html</b>';
    String? rtf = r'{\rtf1 seeded}';
    Uint8List? png;
    List<String>? files;
    var platformChannelCalls = 0;

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (_) async {
      platformChannelCalls++;
      return null;
    });
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      final args = (call.arguments as Map<Object?, Object?>?) ?? const <Object?, Object?>{};
      switch (call.method) {
        case 'readText':
          return plain;
        case 'writeText':
          plain = args['text'] as String?;
          html = null;
          rtf = null;
          png = null;
          files = null;
          return null;
        case 'hasText':
          return plain != null && plain!.isNotEmpty;
        case 'clear':
          plain = null;
          html = null;
          rtf = null;
          png = null;
          files = null;
          return null;
        case 'readRich':
          if (plain == null && html == null && rtf == null) return null;
          return <String, Object?>{'plainText': plain, 'html': html, 'rtf': rtf};
        case 'writeRich':
          plain = args['plainText'] as String?;
          html = args['html'] as String?;
          rtf = args['rtf'] as String?;
          png = null;
          files = null;
          return null;
        case 'readImagePng':
          return png;
        case 'writeImagePng':
          plain = null;
          html = null;
          rtf = null;
          files = null;
          png = args['png'] as Uint8List?;
          return null;
        case 'readFiles':
          return files;
        case 'writeFiles':
          plain = null;
          html = null;
          rtf = null;
          png = null;
          files = (args['paths'] as List<Object?>).cast<String>();
          return null;
        case 'hasFormat':
          return switch (args['format']) {
            'plainText' => plain != null && plain!.isNotEmpty,
            'html' => html != null && html!.isNotEmpty,
            'rtf' => rtf != null && rtf!.isNotEmpty,
            'imagePng' => png != null,
            'fileList' => files != null && files!.isNotEmpty,
            _ => throw PlatformException(code: 'NV_${ModStatus.invalidArg.code}', message: 'unknown format'),
          };
        default:
          throw MissingPluginException();
      }
    });
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, null);
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null);
    });

    final clip = FlutterClipboardAdapter();

    // Calling primeCache() / readTextAsync() ONLY primes plainText; rich/png/files stay unprimed!
    expect(await clip.primeCache(), 'seeded-plain');
    expect(clip.readTextSync(), 'seeded-plain');
    expect(clip.hasTextSync(), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.plainText), isTrue);
    expect(clip.readRichSync, _throwsStatus(ModStatus.unsupported));
    expect(() => clip.hasFormatSync(ClipboardFormat.html), _throwsStatus(ModStatus.unsupported));
    expect(() => clip.hasFormatSync(ClipboardFormat.rtf), _throwsStatus(ModStatus.unsupported));
    expect(clip.readImagePngSync, _throwsStatus(ModStatus.unsupported));
    expect(() => clip.hasFormatSync(ClipboardFormat.imagePng), _throwsStatus(ModStatus.unsupported));
    expect(clip.readFilesSync, _throwsStatus(ModStatus.unsupported));
    expect(() => clip.hasFormatSync(ClipboardFormat.fileList), _throwsStatus(ModStatus.unsupported));

    // Rich HTML + RTF + plain text round-trip (full-replacement write primes all slots).
    const richPayload = RichClipboardPayload(
      plainText: 'Hello',
      html: '<b>Hello</b>',
      rtf: r'{\rtf1 \b Hello}',
    );
    await clip.writeRichAsync(richPayload);
    expect(clip.hasFormatSync(ClipboardFormat.plainText), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.html), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.rtf), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isFalse);
    expect(await clip.hasFormatAsync(ClipboardFormat.html), isTrue);
    expect(await clip.hasFormatAsync(ClipboardFormat.rtf), isTrue);
    final readRich = await clip.readRichAsync();
    expect(readRich?.plainText, 'Hello');
    expect(readRich?.html, '<b>Hello</b>');
    expect(readRich?.rtf, r'{\rtf1 \b Hello}');
    expect(clip.readRichSync()?.html, '<b>Hello</b>');

    // Calling readTextAsync() returning the same plainText does NOT silently retain stale HTML/RTF.
    html = null;
    rtf = null;
    expect(await clip.readTextAsync(), 'Hello');
    expect(clip.readTextSync(), 'Hello');
    expect(clip.readRichSync, _throwsStatus(ModStatus.unsupported));
    expect(() => clip.hasFormatSync(ClipboardFormat.html), _throwsStatus(ModStatus.unsupported));

    // PNG image round-trip, and readTextAsync() returning null MUST NOT wipe _cachedPng!
    final sample = _samplePng();
    await clip.writeImagePngAsync(sample);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.plainText), isFalse);
    expect(await clip.hasFormatAsync(ClipboardFormat.imagePng), isTrue);
    expect(clip.readImagePngSync(), sample);
    expect(await clip.readImagePngAsync(), sample);
    expect(await clip.readTextAsync(), isNull);
    expect(clip.readImagePngSync(), sample);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isTrue);

    // FileList round-trip, and readTextAsync() returning null MUST NOT wipe _cachedFiles!
    await clip.writeFilesAsync(<String>['/tmp/a.png', '/tmp/b.pdf']);
    expect(clip.hasFormatSync(ClipboardFormat.fileList), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isFalse);
    expect(await clip.hasFormatAsync(ClipboardFormat.fileList), isTrue);
    expect(clip.readFilesSync(), <String>['/tmp/a.png', '/tmp/b.pdf']);
    expect(await clip.readFilesAsync(), <String>['/tmp/a.png', '/tmp/b.pdf']);
    expect(await clip.readTextAsync(), isNull);
    expect(clip.readFilesSync(), <String>['/tmp/a.png', '/tmp/b.pdf']);
    expect(clip.hasFormatSync(ClipboardFormat.fileList), isTrue);

    // Clear resets all formats natively.
    await clip.clearAsync();
    expect(clip.hasFormatSync(ClipboardFormat.fileList), isFalse);
    expect(await clip.readFilesAsync(), isNull);
    expect(await clip.readImagePngAsync(), isNull);
    expect(await clip.readRichAsync(), isNull);
    expect(platformChannelCalls, 0);

    // Operational NV_-2 propagates honestly and does NOT silently fall back to SystemChannels.platform.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      throw PlatformException(code: 'NV_${ModStatus.unsupported.code}', message: 'no FileProvider');
    });
    await expectLater(clip.writeTextAsync('native-unsupported'), _throwsStatus(ModStatus.unsupported));
    expect(platformChannelCalls, 0);
  });

  testWidgets('FlutterClipboardAdapter resolves read-while-write-in-flight and failed-write races', (tester) async {
    const pluginChannel = MethodChannel(nvClipboardFlutterChannelName);
    Completer<void>? writeGate;
    Completer<Object?>? readGate;
    var failNextWrite = false;

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      switch (call.method) {
        case 'writeText':
        case 'writeRich':
        case 'writeImagePng':
        case 'writeFiles':
          if (writeGate != null) {
            final g = writeGate!;
            writeGate = null;
            await g.future;
          }
          if (failNextWrite) {
            failNextWrite = false;
            throw PlatformException(code: 'NV_${ModStatus.ioError.code}', message: 'write failed');
          }
          return null;
        case 'readText':
        case 'readRich':
        case 'readImagePng':
        case 'readFiles':
          if (readGate != null) {
            final g = readGate!;
            readGate = null;
            return g.future;
          }
          return null;
        default:
          return null;
      }
    });
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, null);
    });

    final clip = FlutterClipboardAdapter();

    // 1. readTextAsync started WHILE writeTextAsync is in flight must not clobber the committed write.
    final textWriteGate = Completer<void>();
    final textReadGate = Completer<Object?>();
    writeGate = textWriteGate;
    readGate = textReadGate;
    final pendingTextWrite = clip.writeTextAsync('committed-text');
    final staleTextRead = clip.readTextAsync();
    textWriteGate.complete();
    await pendingTextWrite;
    textReadGate.complete('stale-old-text');
    expect(await staleTextRead, 'committed-text');
    expect(clip.readTextSync(), 'committed-text');

    // 2. readRichAsync started WHILE writeRichAsync is in flight must not clobber the committed write.
    const newRich = RichClipboardPayload(plainText: 'New', html: '<i>New</i>', rtf: null);
    final richWriteGate = Completer<void>();
    final richReadGate = Completer<Object?>();
    writeGate = richWriteGate;
    readGate = richReadGate;
    final pendingRichWrite = clip.writeRichAsync(newRich);
    final staleRichRead = clip.readRichAsync();
    richWriteGate.complete();
    await pendingRichWrite;
    richReadGate.complete(<String, Object?>{'plainText': 'Old', 'html': '<b>Old</b>'});
    expect((await staleRichRead)?.html, '<i>New</i>');
    expect(clip.readRichSync()?.html, '<i>New</i>');

    // 3. readImagePngAsync started WHILE writeImagePngAsync is in flight must not clobber the committed PNG.
    final newPng = _samplePng(2);
    final oldPng = _samplePng(1);
    final pngWriteGate = Completer<void>();
    final pngReadGate = Completer<Object?>();
    writeGate = pngWriteGate;
    readGate = pngReadGate;
    final pendingPngWrite = clip.writeImagePngAsync(newPng);
    final stalePngRead = clip.readImagePngAsync();
    pngWriteGate.complete();
    await pendingPngWrite;
    pngReadGate.complete(oldPng);
    expect(await stalePngRead, newPng);
    expect(clip.readImagePngSync(), newPng);

    // 4. readFilesAsync started WHILE writeFilesAsync is in flight must not clobber the committed files.
    final filesWriteGate = Completer<void>();
    final filesReadGate = Completer<Object?>();
    writeGate = filesWriteGate;
    readGate = filesReadGate;
    final pendingFilesWrite = clip.writeFilesAsync(<String>['/tmp/new.txt']);
    final staleFilesRead = clip.readFilesAsync();
    filesWriteGate.complete();
    await pendingFilesWrite;
    filesReadGate.complete(<String>['/tmp/old.txt']);
    expect(await staleFilesRead, <String>['/tmp/new.txt']);
    expect(clip.readFilesSync(), <String>['/tmp/new.txt']);

    // 5. Failed writeTextAsync does NOT discard a concurrent valid OS read.
    final liveReadGate = Completer<Object?>();
    final failWriteGate = Completer<void>();
    readGate = liveReadGate;
    writeGate = failWriteGate;
    failNextWrite = true;
    final concurrentRead = clip.readTextAsync();
    final failingWrite = clip.writeTextAsync('will-fail');
    failWriteGate.complete();
    await expectLater(failingWrite, _throwsStatus(ModStatus.ioError));
    liveReadGate.complete('live-os-text');
    expect(await concurrentRead, 'live-os-text');
    expect(clip.readTextSync(), 'live-os-text');
  });

  testWidgets('FlutterClipboardAdapter sync write failure invalidates all primed slots', (tester) async {
    const pluginChannel = MethodChannel(nvClipboardFlutterChannelName);
    var shouldFail = true;
    Completer<void>? gate;
    final asyncErrors = <Object>[];

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      if (gate != null) {
        final g = gate!;
        gate = null;
        await g.future;
      }
      if (shouldFail) {
        throw PlatformException(code: 'NV_${ModStatus.ioError.code}', message: 'sync channel failed');
      }
      return null;
    });
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, null);
    });

    final clip = FlutterClipboardAdapter(onAsyncError: (err, _) => asyncErrors.add(err));

    void expectAllSlotsUnprimed() {
      expect(clip.readTextSync, _throwsStatus(ModStatus.unsupported));
      expect(clip.hasTextSync, _throwsStatus(ModStatus.unsupported));
      expect(clip.readRichSync, _throwsStatus(ModStatus.unsupported));
      expect(clip.readImagePngSync, _throwsStatus(ModStatus.unsupported));
      expect(clip.readFilesSync, _throwsStatus(ModStatus.unsupported));
      for (final fmt in ClipboardFormat.values) {
        expect(() => clip.hasFormatSync(fmt), _throwsStatus(ModStatus.unsupported));
      }
    }

    // All 5 *Sync mutators invalidate every slot on async channel failure.
    clip.writeTextSync('t');
    await clip.flushPending();
    expectAllSlotsUnprimed();

    clip.writeRichSync(const RichClipboardPayload(plainText: 'p', html: '<b>p</b>', rtf: null));
    await clip.flushPending();
    expectAllSlotsUnprimed();

    clip.writeImagePngSync(_samplePng());
    await clip.flushPending();
    expectAllSlotsUnprimed();

    clip.writeFilesSync(<String>['/tmp/a.txt']);
    await clip.flushPending();
    expectAllSlotsUnprimed();

    clip.clearSync();
    await clip.flushPending();
    expectAllSlotsUnprimed();
    expect(asyncErrors.length, 5);

    // An older failed sync write must NOT invalidate a newer succeeded sync write.
    final slowFailGate = Completer<void>();
    gate = slowFailGate;
    shouldFail = true;
    clip.writeTextSync('stale-failing');
    shouldFail = false;
    clip.writeTextSync('newer-succeeding');
    slowFailGate.complete();
    await clip.flushPending();
    expect(clip.readTextSync(), 'newer-succeeding');
    expect(clip.hasTextSync(), isTrue);
  });
}
