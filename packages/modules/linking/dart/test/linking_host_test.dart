import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:nve_linking_dart/nve_linking_dart.dart';
import 'package:test/test.dart';

final class _FakeLinkingAdapter implements LinkingPlatformAdapter {
  final List<String> opened = <String>[];
  final Set<String> supportedSchemes = <String>{'https', 'http', 'nve'};

  @override
  void openUrl(Uri uri) => opened.add(uri.toString());

  @override
  bool canOpenUrl(Uri uri) => supportedSchemes.contains(uri.scheme.toLowerCase());
}

typedef _OpenUrlDart = int Function(ffi.Pointer<ffi.Void>, NveSurfaceToken, ffi.Pointer<ffi.Uint8>, int);
typedef _CanOpenUrlDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
);
typedef _InitialUrlDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);

void main() {
  test('DartLinkingHost pending URL queue is FIFO, loss-free, deduplicated, and bounded', () {
    final emitted = <String>[];
    final host = DartLinkingHost(initialUrl: 'nve://launch/1', eventEmitter: (_, url) {
      emitted.add(url);
      return ModStatus.ok.code;
    });

    // Cold start: the launch URL is queued before any surface binds and delivered exactly once.
    expect(host.takePendingUrl(), 'nve://launch/1');
    expect(host.takePendingUrl(), isNull);
    expect(host.initialUrl(), 'nve://launch/1');

    // Several URLs received while unbound keep FIFO order; each also emits one wake event.
    expect(host.handleIncomingUrl('nve://a'), ModStatus.ok.code);
    expect(host.onUrlOpened('nve://b'), ModStatus.ok.code);
    expect(emitted, ['nve://a', 'nve://b']);
    expect(host.takePendingUrl(), 'nve://a');
    expect(host.takePendingUrl(), 'nve://b');
    expect(host.takePendingUrl(), isNull);

    // Invalid URLs are rejected and never queued.
    expect(host.handleIncomingUrl('not a url'), ModStatus.invalidArg.code);
    expect(() => host.setInitialUrl(''), throwsA(isA<DirectException>()));
    expect(host.takePendingUrl(), isNull);

    // Overflow evicts the oldest; a bounded drain returns exactly the newest entries.
    const total = maxPendingLinkingUrls + 5;
    for (var i = 0; i < total; i++) {
      host.handleIncomingUrl('nve://burst/$i');
    }
    final drained = <String>[];
    for (var i = 0; i <= maxPendingLinkingUrls; i++) {
      final url = host.takePendingUrl();
      if (url == null) break;
      drained.add(url);
    }
    expect(drained, [for (var i = total - maxPendingLinkingUrls; i < total; i++) 'nve://burst/$i']);
  });

  test('validateLinkingUrl enforces strict RFC 3986 scheme and dangerous-scheme blocking', () {
    expect(validateLinkingUrl('https://example.com/a?b=1').scheme, 'https');
    expect(validateLinkingUrl('nve://open/doc?id=42', denyDangerousSchemes: true).scheme, 'nve');
    expect(validateLinkingUrl('nve://open/🚀').scheme, 'nve');

    for (final bad in <String>[
      '',
      'not a url',
      'https://example.com/has space',
      'https://example.com/\nnewline',
      '123://bad-scheme-start',
      'https:',
      'https://',
      'no-scheme-path',
      'nve://app/\uD800',
      'nve://app/\uD800tail',
      'nve://app/\uDC00',
    ]) {
      expect(
        () => validateLinkingUrl(bad),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
        reason: 'expected invalidArg for "$bad"',
      );
    }

    for (final dangerous in <String>[
      'javascript:alert(1)',
      'vbscript:msgbox(1)',
      'data:text/html,hi',
      'file:///etc/passwd',
      r'C:\Windows\System32\cmd.exe',
      r'nve://host\unc',
    ]) {
      expect(
        () => validateLinkingUrl(dangerous, denyDangerousSchemes: true),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
        reason: 'expected denied scheme for "$dangerous"',
      );
    }
  });

  test('DartLinkingHost manages cold-start initialUrl, canOpenUrl, openUrl, and url_received events', () {
    final adapter = _FakeLinkingAdapter();
    final host = DartLinkingHost(adapter: adapter);

    expect(host.initialUrl(), isNull);
    expect(host.canOpenUrl('https://example.com'), isTrue);
    expect(host.canOpenUrl('nve-bogus-999://x'), isFalse);
    expect(host.canOpenUrl('javascript:alert(1)'), isFalse);
    expect(host.canOpenUrl(r'nve://host\unc'), isFalse);
    expect(host.canOpenUrl(r'nve://host/path?q=a\b'), isTrue);

    host.openUrl('https://example.com/docs');
    expect(adapter.opened, ['https://example.com/docs']);

    final emitted = <(int, int, String)>[];
    final sinkCallable = ffi.NativeCallable<NveDirectEventSinkNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> _,
        NveSurfaceToken target,
        int serviceId,
        int eventId,
        int flags,
        ffi.Pointer<ffi.Uint8> ptr,
        int len,
      ) {
        expect(serviceId, LinkingHostRegistration.serviceId);
        expect(eventId, 1);
        expect(flags, 0);
        final ev = LinkingUrlReceivedEvent.decodeWire(directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0));
        emitted.add((target.surfaceId, target.reloadGen, ev.url));
        return ModStatus.ok.code;
      },
      exceptionalReturn: -8,
    );

    final reg = LinkingHostRegistration(host);
    try {
      final sink = ffi.Struct.create<NveDirectEventSink>()
        ..sinkCtx = ffi.nullptr
        ..emitFn = sinkCallable.nativeFunction;
      host.attachEventSink(sink);

      expect(host.onUrlOpened('not valid url'), ModStatus.invalidArg.code);
      expect(host.onUrlOpened('nve://app/\uD800'), ModStatus.invalidArg.code);
      expect(host.onUrlOpened('nve://app/first'), ModStatus.ok.code);
      expect(host.onUrlOpened('nve://app/second', target: nveSurfaceToken(surfaceId: 4, reloadGen: 2)), ModStatus.ok.code);
      // Cold-start initialUrl latches on first valid incoming URL and stays stable.
      expect(host.initialUrl(), 'nve://app/first');
      expect(emitted, [(0, 0, 'nve://app/first'), (4, 2, 'nve://app/second')]);

      // Verify C-ABI thunks directly.
      final ops = reg.opsPointer.ref;
      final openFn = ops.openUrl.asFunction<_OpenUrlDart>();
      final canFn = ops.canOpenUrl.asFunction<_CanOpenUrlDart>();
      final initFn = ops.initialUrl.asFunction<_InitialUrlDart>();
      final surface = nveSurfaceToken(surfaceId: 4, reloadGen: 2);

      HybridArena.using<void>((arena) {
        final s = arena.strSlice('nve://ffi-open');
        expect(openFn(ops.hostCtx, surface, s.ptr, s.len), ModStatus.ok.code);
        final outCan = arena.allocBytes(1);
        expect(canFn(ops.hostCtx, surface, s.ptr, s.len, outCan), ModStatus.ok.code);
        expect(outCan.value, 1);

        final sinkCollector = DirectBytesSink();
        try {
          expect(initFn(ops.hostCtx, surface, sinkCollector.nativeFunction, sinkCollector.context), ModStatus.ok.code);
          expect(sinkCollector.takeString(), 'nve://app/first');
        } finally {
          sinkCollector.close();
        }
      });

      host.detachEventSink();
      expect(host.onUrlOpened('nve://app/after-detach'), ModStatus.ok.code);
      expect(emitted.length, 2);
    } finally {
      reg.close();
      sinkCallable.close();
    }
  });
}
