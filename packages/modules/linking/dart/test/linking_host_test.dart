import 'dart:ffi' as ffi;

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:nve_linking_dart/nve_linking_dart.dart';
import 'package:test/test.dart';

import 'src/linking_contract_vectors.generated.dart';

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
typedef _TakePendingUrlDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);

void main() {
  test('contract validation vectors', () {
    expect(maxPendingLinkingUrls, contractMaxPendingUrls);
    expect(maxLinkingUrlBytes, contractMaxUrlBytes);
    for (final (i, (input, expected)) in validationVectors.indexed) {
      expect(contractValidateLinkingUrl(input), expected, reason: 'validation vector $i');
    }
  });

  test('contract queue script', () {
    final q = PendingUrlQueue();
    for (final (i, (kind, surface, url, accepted)) in queueScript.indexed) {
      switch (kind) {
        case StepKind.enqueue:
          expect(q.enqueue(url!, surface), accepted, reason: 'step $i');
        case StepKind.enqueueLaunch:
          expect(q.enqueueLaunch(url!, surface), accepted, reason: 'step $i');
        case StepKind.take:
          expect(q.take(surface), url, reason: 'step $i');
        case StepKind.discard:
          q.discard(surface);
      }
    }
    expect(q.length, 0);
  });

  test('DartLinkingHost enqueues before emitting a payload-free, broadcast wake-up', () {
    late final DartLinkingHost host;
    final drained = <String?>[];
    final targets = <int>[];
    final s3 = nveSurfaceToken(surfaceId: 3, reloadGen: 1);
    host = DartLinkingHost(eventEmitter: (target) {
      targets.add(target.surfaceId);
      drained.add(host.takePendingUrl(s3)); // The woken surface 3 drains its own entries.
      return ModStatus.ok.code;
    });
    expect(host.handleIncomingUrl(' nve://inside-sink\n', target: s3), ModStatus.ok.code);
    expect(drained, ['nve://inside-sink']);
    expect(targets, [0]);

    // Rejected input neither queues nor wakes.
    expect(host.onUrlOpened('not a url'), ModStatus.invalidArg.code);
    expect(targets, [0]);

    // Launch replay is idempotent while undrained; a destroyed surface's entries are dropped.
    host.eventEmitter = (_) => ModStatus.ok.code;
    expect(host.deliverLaunchUrl('nve://launch'), ModStatus.ok.code);
    expect(host.deliverLaunchUrl('nve://launch'), ModStatus.ok.code);
    expect(host.handleIncomingUrl('nve://dead', target: nveSurfaceToken(surfaceId: 5)), ModStatus.ok.code);
    host.discardSurface(5);
    final s5 = nveSurfaceToken(surfaceId: 5);
    expect(host.takePendingUrl(s5), 'nve://launch');
    expect(host.takePendingUrl(s5), isNull);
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

  test('DartLinkingHost canOpenUrl, openUrl, native url_received wake-ups, and C-ABI take', () {
    final adapter = _FakeLinkingAdapter();
    final host = DartLinkingHost(adapter: adapter);
    final s0 = nveSurfaceToken();

    expect(host.canOpenUrl(s0, 'https://example.com'), isTrue);
    expect(host.canOpenUrl(s0, ' https://example.com\t'), isTrue);
    expect(host.canOpenUrl(s0, 'nve-bogus-999://x'), isFalse);
    expect(host.canOpenUrl(s0, 'javascript:alert(1)'), isFalse);
    expect(host.canOpenUrl(s0, r'nve://host\unc'), isFalse);
    expect(host.canOpenUrl(s0, r'nve://host/path?q=a\b'), isTrue);

    host.openUrl(s0, 'https://example.com/docs');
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
        // Payload-free wake-up: the URL is already queued, so draining inside the sink sees it.
        expect(len, 0);
        // Broadcast wake-up; surface 4 (reload generation 2) drains its own and broadcast entries.
        emitted.add((target.surfaceId, target.reloadGen, host.takePendingUrl(nveSurfaceToken(surfaceId: 4, reloadGen: 2)) ?? ''));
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
      expect(emitted, [(0, 0, 'nve://app/first'), (0, 0, 'nve://app/second')]);

      // Verify C-ABI thunks directly.
      final ops = reg.opsPointer.ref;
      final openFn = ops.openUrl.asFunction<_OpenUrlDart>();
      final canFn = ops.canOpenUrl.asFunction<_CanOpenUrlDart>();
      final takeFn = ops.takePendingUrl.asFunction<_TakePendingUrlDart>();
      final surface = nveSurfaceToken(surfaceId: 4, reloadGen: 2);

      HybridArena.using<void>((arena) {
        final s = arena.strSlice('nve://ffi-open');
        expect(openFn(ops.hostCtx, surface, s.ptr, s.len), ModStatus.ok.code);
        final outCan = arena.allocBytes(1);
        expect(canFn(ops.hostCtx, surface, s.ptr, s.len, outCan), ModStatus.ok.code);
        expect(outCan.value, 1);

        // Detached: queued silently, then popped exactly once through the C-ABI thunk.
        host.detachEventSink();
        expect(host.onUrlOpened('nve://app/after-detach', target: surface), ModStatus.ok.code);
        expect(emitted.length, 2);
        final sinkCollector = DirectBytesSink();
        try {
          expect(takeFn(ops.hostCtx, surface, sinkCollector.nativeFunction, sinkCollector.context), ModStatus.ok.code);
          expect(sinkCollector.takeString(), 'nve://app/after-detach');
          expect(takeFn(ops.hostCtx, surface, sinkCollector.nativeFunction, sinkCollector.context), ModStatus.okNone.code);
        } finally {
          sinkCollector.close();
        }
      });
    } finally {
      reg.close();
      sinkCallable.close();
    }
  });
}
