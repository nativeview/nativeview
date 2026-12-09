import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_linking_dart/nativeview_linking_dart.dart';
import 'package:test/test.dart';

import 'src/linking_contract_vectors.generated.dart';

final class _FakeLinkingAdapter implements LinkingPlatformAdapter {
  final List<String> opened = <String>[];
  final Set<String> supportedSchemes = <String>{'https', 'http', 'nv'};

  @override
  void openUrl(Uri uri) => opened.add(uri.toString());

  @override
  bool canOpenUrl(Uri uri) => supportedSchemes.contains(uri.scheme.toLowerCase());
}

typedef _OpenUrlDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, ffi.Pointer<ffi.Uint8>, int);
typedef _CanOpenUrlDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.Uint8>,
);
typedef _TakePendingUrlDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);

void main() {
  test('contract validation vectors', () {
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
    final s3 = nvSurfaceToken(surfaceId: 3, reloadGen: 1);
    host = DartLinkingHost(eventEmitter: (target) {
      targets.add(target.surfaceId);
      drained.add(host.takePendingUrl(s3)); // The woken surface 3 drains its own entries.
      return ModStatus.ok.code;
    });
    expect(host.handleIncomingUrl(' nv://inside-sink\n', target: s3), ModStatus.ok.code);
    expect(drained, ['nv://inside-sink']);
    expect(targets, [0]);

    // Rejected input neither queues nor wakes.
    expect(host.onUrlOpened('not a url'), ModStatus.invalidArg.code);
    expect(targets, [0]);

    // Launch replay is idempotent while undrained; a destroyed surface's entries are dropped.
    host.eventEmitter = (_) => ModStatus.ok.code;
    expect(host.deliverLaunchUrl('nv://launch'), ModStatus.ok.code);
    expect(host.deliverLaunchUrl('nv://launch'), ModStatus.ok.code);
    expect(host.handleIncomingUrl('nv://dead', target: nvSurfaceToken(surfaceId: 5)), ModStatus.ok.code);
    host.discardSurface(5);
    final s5 = nvSurfaceToken(surfaceId: 5);
    expect(host.takePendingUrl(s5), 'nv://launch');
    expect(host.takePendingUrl(s5), isNull);
  });

  test('validateLinkingUrl enforces strict RFC 3986 scheme and dangerous-scheme blocking', () {
    expect(validateLinkingUrl('https://example.com/a?b=1').scheme, 'https');
    expect(validateLinkingUrl('nv://open/doc?id=42', denyDangerousSchemes: true).scheme, 'nv');
    expect(validateLinkingUrl('nv://open/🚀').scheme, 'nv');

    for (final bad in <String>[
      '',
      'not a url',
      'https://example.com/has space',
      'https://example.com/\nnewline',
      '123://bad-scheme-start',
      'https:',
      'https://',
      'no-scheme-path',
      'nv://app/\uD800',
      'nv://app/\uD800tail',
      'nv://app/\uDC00',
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
      r'nv://host\unc',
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
    final s0 = nvSurfaceToken();

    expect(host.canOpenUrl(s0, 'https://example.com'), isTrue);
    expect(host.canOpenUrl(s0, ' https://example.com\t'), isTrue);
    expect(host.canOpenUrl(s0, 'nv-bogus-999://x'), isFalse);
    expect(host.canOpenUrl(s0, 'javascript:alert(1)'), isFalse);
    expect(host.canOpenUrl(s0, r'nv://host\unc'), isFalse);
    expect(host.canOpenUrl(s0, r'nv://host/path?q=a\b'), isTrue);

    host.openUrl(s0, 'https://example.com/docs');
    expect(adapter.opened, ['https://example.com/docs']);

    final emitted = <(int, int, String)>[];
    final sinkCallable = ffi.NativeCallable<NvDirectEventSinkNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> _,
        NvSurfaceToken target,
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
        emitted.add((target.surfaceId, target.reloadGen, host.takePendingUrl(nvSurfaceToken(surfaceId: 4, reloadGen: 2)) ?? ''));
        return ModStatus.ok.code;
      },
      exceptionalReturn: -8,
    );

    final reg = LinkingHostRegistration(host);
    try {
      final sink = ffi.Struct.create<NvDirectEventSink>()
        ..sinkCtx = ffi.nullptr
        ..emitFn = sinkCallable.nativeFunction;
      host.attachEventSink(sink);

      expect(host.onUrlOpened('not valid url'), ModStatus.invalidArg.code);
      expect(host.onUrlOpened('nv://app/\uD800'), ModStatus.invalidArg.code);
      expect(host.onUrlOpened('nv://app/first'), ModStatus.ok.code);
      expect(host.onUrlOpened('nv://app/second', target: nvSurfaceToken(surfaceId: 4, reloadGen: 2)), ModStatus.ok.code);
      expect(emitted, [(0, 0, 'nv://app/first'), (0, 0, 'nv://app/second')]);

      // Verify C-ABI thunks directly.
      final ops = reg.opsPointer.ref;
      final openFn = ops.openUrl.asFunction<_OpenUrlDart>();
      final canFn = ops.canOpenUrl.asFunction<_CanOpenUrlDart>();
      final takeFn = ops.takePendingUrl.asFunction<_TakePendingUrlDart>();
      final surface = nvSurfaceToken(surfaceId: 4, reloadGen: 2);

      HybridArena.using<void>((arena) {
        final s = arena.strSlice('nv://ffi-open');
        expect(openFn(ops.hostCtx, surface, s.ptr, s.len), ModStatus.ok.code);
        final outCan = arena.allocBytes(1);
        expect(canFn(ops.hostCtx, surface, s.ptr, s.len, outCan), ModStatus.ok.code);
        expect(outCan.value, 1);

        // Detached: queued silently, then popped exactly once through the C-ABI thunk.
        host.detachEventSink();
        expect(host.onUrlOpened('nv://app/after-detach', target: surface), ModStatus.ok.code);
        expect(emitted.length, 2);
        final sinkCollector = DirectBytesSink();
        try {
          expect(takeFn(ops.hostCtx, surface, sinkCollector.nativeFunction, sinkCollector.context), ModStatus.ok.code);
          expect(sinkCollector.takeString(), 'nv://app/after-detach');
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

  test('DartLinkingHost routes queue through libnv_runtime nv_linking_queue_* when attached', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty) return;
    final lib = ffi.DynamicLibrary.open(libPath);
    final host = DartLinkingHost(runtimeLibrary: lib);
    try {
      for (final (i, (kind, surface, url, accepted)) in queueScript.indexed) {
        final tok = nvSurfaceToken(surfaceId: surface);
        switch (kind) {
          case StepKind.enqueue:
            final rc = host.handleIncomingUrl(url!, target: tok);
            expect(rc == ModStatus.ok.code, accepted, reason: 'native step $i');
          case StepKind.enqueueLaunch:
            final rc = host.deliverLaunchUrl(url!, target: tok);
            expect(rc == ModStatus.ok.code, accepted, reason: 'native step $i');
          case StepKind.take:
            expect(host.takePendingUrl(tok), url, reason: 'native step $i');
          case StepKind.discard:
            host.discardSurface(surface);
        }
      }
      expect(host.takePendingUrl(nvSurfaceToken()), isNull);
    } finally {
      host.dispose();
    }
  });

  test('DartLinkingHost drains cold-start entries on attachRuntime, deduplicates launch URLs, enforces 16-entry cap, and disposes/re-attaches cleanly', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty) return;
    final lib1 = ffi.DynamicLibrary.open(libPath);
    final lib2 = ffi.DynamicLibrary.open(libPath);
    final s1 = nvSurfaceToken(surfaceId: 1);
    final s2 = nvSurfaceToken(surfaceId: 2);
    final host = DartLinkingHost();
    try {
      // Cold-start URLs queued before attachRuntime land in _fallback.
      expect(host.isRuntimeAttached, isFalse);
      expect(host.deliverLaunchUrl('nv://cold/launch'), ModStatus.ok.code);
      expect(host.handleIncomingUrl('nv://cold/s2', target: s2), ModStatus.ok.code);
      expect(host.handleIncomingUrl('nv://cold/broadcast'), ModStatus.ok.code);

      // Attaching runtime drains all cold-start entries into Rust in FIFO order.
      expect(host.attachRuntime(lib1), isTrue);
      expect(host.isRuntimeAttached, isTrue);

      // Replaying the same cold-start launch URL after attach MUST deduplicate in Rust (no split-brain).
      expect(host.deliverLaunchUrl('nv://cold/launch'), ModStatus.ok.code);
      // Surface 1 sees broadcast entries in FIFO order and does not see surface 2's entry.
      expect(host.takePendingUrl(s1), 'nv://cold/launch');
      expect(host.takePendingUrl(s1), 'nv://cold/broadcast');
      expect(host.takePendingUrl(s1), isNull);
      // Surface 2 still receives its migrated targeted entry.
      expect(host.takePendingUrl(s2), 'nv://cold/s2');
      expect(host.takePendingUrl(s2), isNull);
      // Repeated empty take hits nv_linking_queue_len == 0 fast path without error.
      expect(host.takePendingUrl(s1), isNull);

      // Combined cap across pre-attach + post-attach MUST stay strictly NvDeepLinkPolicy.maxPendingUrls (16).
      host.dispose();
      expect(host.isRuntimeAttached, isFalse);
      final cap = NvDeepLinkPolicy.maxPendingUrls;
      for (var i = 0; i < 10; i++) {
        expect(host.handleIncomingUrl('nv://pre/$i'), ModStatus.ok.code);
      }
      expect(host.attachRuntime(lib1), isTrue);
      for (var i = 0; i < 10; i++) {
        expect(host.handleIncomingUrl('nv://post/$i'), ModStatus.ok.code);
      }
      final drained = <String>[];
      while (true) {
        final next = host.takePendingUrl(s1);
        if (next == null) break;
        drained.add(next);
      }
      expect(drained.length, cap);
      expect(drained.first, 'nv://pre/4');
      expect(drained.last, 'nv://post/9');

      // Re-attaching with a fresh DynamicLibrary instance replaces the old native queue cleanly,
      // and dispose() is idempotent.
      expect(host.attachRuntime(lib2), isTrue);
      expect(host.isRuntimeAttached, isTrue);
      expect(host.handleIncomingUrl('nv://lib2/ok'), ModStatus.ok.code);
      expect(host.takePendingUrl(s1), 'nv://lib2/ok');
      expect(host.takePendingUrl(s1), isNull);
      host.dispose();
      host.dispose();
      expect(host.isRuntimeAttached, isFalse);
    } finally {
      host.dispose();
    }
  });
}
