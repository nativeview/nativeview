/// Web-safe (zero `dart:ffi`, zero `dart:io`) import and lifecycle tests for
/// `package:nativeview_camera_flutter/web.dart` and `package:nativeview_flutter/web.dart`.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_camera_flutter/web.dart';
import 'package:nativeview_flutter/web.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('web.dart barrel exposes CameraTextureLayerPainter, registry, and policy with zero dart:ffi/dart:io', () {
    final registry = FlutterCameraTextureRegistry();
    addTearDown(registry.dispose);

    final painter = CameraTextureLayerPainter(registry: registry);
    expect(painter.tableKey, CameraPreviewTable.key);
    expect(painter.repaint, same(registry));

    final rect = CameraTextureLayerPainter.computeDestRect(
      const Rect.fromLTWH(0, 0, 200, 100),
      1920,
      1080,
      NvCameraResizeMode.contain,
    );
    expect(rect.height, closeTo(100.0, 1e-4));
    expect(CameraPolicyHelpers.defaultSnapshotQuality, NvCameraPolicy.cameraDefaultSnapshotQuality);
    expect(NvScenePainter(layerPainters: <NvTableLayerPainter>[painter]).hasLayerPainters, isTrue);
  });

  test('FlutterCameraTextureRegistry releases texture and skips notifyListeners when disposed mid-acquire', () async {
    const channel = MethodChannel('io.github.nativeview.camera/web_dispose_test');
    final acquireCompleter = Completer<Map<String, Object?>>();
    final releasedSessions = <int>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        if (call.method == 'acquireTexture') {
          return acquireCompleter.future;
        }
        if (call.method == 'releaseTexture') {
          final args = call.arguments as Map<Object?, Object?>;
          releasedSessions.add(args['sessionId'] as int);
          return null;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    var notifications = 0;
    registry.addListener(() => notifications++);

    final pending = registry.acquireTexture(7, width: 1280, height: 720);
    registry.dispose();
    expect(registry.isDisposed, isTrue);

    acquireCompleter.complete(<String, Object?>{
      'textureId': 55,
      'width': 1280,
      'height': 720,
    });
    final entry = await pending;
    expect(entry, isNull);
    expect(releasedSessions, <int>[7]);
    expect(notifications, 0);

    // Post-dispose local mutations remain no-ops without throwing FlutterError.
    registry.register(const CameraTextureEntry(sessionId: 8, textureId: 99));
    registry.updateGeometry(8, width: 640, height: 480);
    registry.unregister(8);
    expect(registry.length, 0);
  });

  test('FlutterCameraTextureRegistry cancels mid-acquire on releaseTexture and releases active entries on dispose', () async {
    const channel = MethodChannel('io.github.nativeview.camera/web_live_release_test');
    final acquireCompleters = <Completer<Map<String, Object?>>>[];
    final releasedSessions = <int>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        if (call.method == 'acquireTexture') {
          final c = Completer<Map<String, Object?>>();
          acquireCompleters.add(c);
          return c.future;
        }
        if (call.method == 'releaseTexture') {
          final args = call.arguments as Map<Object?, Object?>;
          releasedSessions.add(args['sessionId'] as int);
          return null;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    var notifications = 0;
    registry.addListener(() => notifications++);

    // 1. Mid-acquire releaseTexture(sid) on a live registry invalidates the in-flight acquire.
    final pendingStale = registry.acquireTexture(11, width: 1280, height: 720);
    await registry.releaseTexture(11);
    expect(releasedSessions, <int>[11]);

    acquireCompleters[0].complete(<String, Object?>{'textureId': 71, 'width': 1280, 'height': 720});
    final staleResult = await pendingStale;
    expect(staleResult, isNull);
    expect(registry.entryFor(11), isNull);
    expect(releasedSessions, <int>[11, 11]);
    expect(notifications, 0);

    // 2. Subsequent acquireTexture calls on the live registry still succeed, and dispose() releases all active entries.
    releasedSessions.clear();
    final pendingA = registry.acquireTexture(11, width: 1280, height: 720);
    final pendingB = registry.acquireTexture(12, width: 1920, height: 1080);
    acquireCompleters[1].complete(<String, Object?>{'textureId': 72, 'width': 1280, 'height': 720});
    acquireCompleters[2].complete(<String, Object?>{'textureId': 73, 'width': 1920, 'height': 1080});
    final entryA = await pendingA;
    final entryB = await pendingB;
    expect(entryA?.textureId, 72);
    expect(entryB?.textureId, 73);
    expect(registry.length, 2);

    final notifyCountBeforeDispose = notifications;
    registry.dispose();
    await Future<void>.delayed(Duration.zero);
    expect(registry.length, 0);
    expect(releasedSessions, unorderedEquals(<int>[11, 12]));
    expect(notifications, notifyCountBeforeDispose);
  });

  test('stale acquire after release+reacquire or overlapping acquire never destroys newer live texture and cleans up maps', () async {
    const channel = MethodChannel('io.github.nativeview.camera/web_reacquire_race_test');
    final acquireCompleters = <Completer<Map<String, Object?>?>>[];
    final releasedSessions = <int>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        if (call.method == 'acquireTexture') {
          final c = Completer<Map<String, Object?>?>();
          acquireCompleters.add(c);
          return c.future;
        }
        if (call.method == 'releaseTexture') {
          final args = call.arguments as Map<Object?, Object?>;
          releasedSessions.add(args['sessionId'] as int);
          return null;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    addTearDown(registry.dispose);

    // 1. Rapid acquire(11) -> release(11) -> acquire(11) where stale f1 resolves AFTER live f2.
    final f1 = registry.acquireTexture(11, width: 1280, height: 720);
    await registry.releaseTexture(11);
    expect(releasedSessions, <int>[11]);

    final f2 = registry.acquireTexture(11, width: 1920, height: 1080);
    acquireCompleters[1].complete(<String, Object?>{'textureId': 82, 'width': 1920, 'height': 1080});
    final entry2 = await f2;
    expect(entry2?.textureId, 82);
    expect(registry.textureIdFor(11), 82);

    acquireCompleters[0].complete(<String, Object?>{'textureId': 81, 'width': 1280, 'height': 720});
    final entry1 = await f1;
    expect(entry1, isNull);
    // Stale f1 must NOT invoke releaseTexture(11) because session 11 is actively desired by f2.
    expect(releasedSessions, <int>[11]);
    expect(registry.textureIdFor(11), 82);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);
    expect(registry.debugUntrackedNativeSessionCount, 0);

    await registry.releaseTexture(11);
    releasedSessions.clear();

    // 2. Overlapping acquire(11) + acquire(11) where f2 resolves before f1.
    final o1 = registry.acquireTexture(11, width: 640, height: 480);
    final o2 = registry.acquireTexture(11, width: 1280, height: 720);
    acquireCompleters[3].complete(<String, Object?>{'textureId': 92, 'width': 1280, 'height': 720});
    final o2Entry = await o2;
    expect(o2Entry?.textureId, 92);

    acquireCompleters[2].complete(<String, Object?>{'textureId': 91, 'width': 640, 'height': 480});
    final o1Entry = await o1;
    expect(o1Entry, isNull);
    expect(releasedSessions, isEmpty);
    expect(registry.textureIdFor(11), 92);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);
    expect(registry.debugUntrackedNativeSessionCount, 0);

    // 3. Overlapping acquire(12) + acquire(12) where stale o3 resolves BEFORE newer o4.
    final o3 = registry.acquireTexture(12, width: 640, height: 480);
    final o4 = registry.acquireTexture(12, width: 1280, height: 720);
    acquireCompleters[4].complete(<String, Object?>{'textureId': 93, 'width': 640, 'height': 480});
    expect(await o3, isNull);
    expect(releasedSessions, isEmpty);

    acquireCompleters[5].complete(<String, Object?>{'textureId': 94, 'width': 1280, 'height': 720});
    final o4Entry = await o4;
    expect(o4Entry?.textureId, 94);
    expect(registry.textureIdFor(12), 94);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 4. Overlapping acquire(13) + acquire(13) where newer fails (null) -> stale earlier acquire cleans up native texture.
    final o5 = registry.acquireTexture(13, width: 640, height: 480);
    final o6 = registry.acquireTexture(13, width: 1280, height: 720);
    acquireCompleters[7].complete(null);
    expect(await o6, isNull);
    acquireCompleters[6].complete(<String, Object?>{'textureId': 95, 'width': 640, 'height': 480});
    expect(await o5, isNull);
    expect(releasedSessions, <int>[13]);
    expect(registry.entryFor(13), isNull);

    await registry.releaseTexture(11);
    await registry.releaseTexture(12);
    releasedSessions.clear();

    // 5. Repeated open/release cycles across distinct sessionIds leave zero map growth in _acquireGen/_inFlightAcquires/_activeSessions.
    for (var sid = 100; sid < 150; sid++) {
      final idx = acquireCompleters.length;
      final fut = registry.acquireTexture(sid, width: 640, height: 480);
      acquireCompleters[idx].complete(<String, Object?>{'textureId': 1000 + sid, 'width': 640, 'height': 480});
      final entry = await fut;
      expect(entry?.textureId, 1000 + sid);
      await registry.releaseTexture(sid);
    }
    expect(registry.length, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugUntrackedNativeSessionCount, 0);
  });

  test('FIFO overlapping acquire failure, dispose, and unregister leave zero leaked textures or map entries', () async {
    const channel = MethodChannel('io.github.nativeview.camera/web_fifo_and_unregister_test');
    final acquireCompleters = <Completer<Map<String, Object?>?>>[];
    final releasedSessions = <int>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        if (call.method == 'acquireTexture') {
          final c = Completer<Map<String, Object?>?>();
          acquireCompleters.add(c);
          return c.future;
        }
        if (call.method == 'releaseTexture') {
          final args = call.arguments as Map<Object?, Object?>;
          releasedSessions.add(args['sessionId'] as int);
          return null;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);

    // 1. FIFO: earlier acquire resolves first (texture registered natively), then newer acquire returns null.
    final f1 = registry.acquireTexture(21, width: 640, height: 480);
    final f2 = registry.acquireTexture(21, width: 1280, height: 720);
    acquireCompleters[0].complete(<String, Object?>{'textureId': 201, 'width': 640, 'height': 480});
    expect(await f1, isNull);
    expect(releasedSessions, isEmpty);
    expect(registry.debugUntrackedNativeSessionCount, 1);

    acquireCompleters[1].complete(null);
    expect(await f2, isNull);
    expect(releasedSessions, <int>[21]);
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 2. FIFO: earlier acquire resolves first, then newer acquire throws PlatformException.
    releasedSessions.clear();
    final e1 = registry.acquireTexture(22, width: 640, height: 480);
    final e2 = registry.acquireTexture(22, width: 1280, height: 720);
    acquireCompleters[2].complete(<String, Object?>{'textureId': 202, 'width': 640, 'height': 480});
    expect(await e1, isNull);
    expect(releasedSessions, isEmpty);

    acquireCompleters[3].completeError(PlatformException(code: 'cam_err', message: 'boom'));
    await expectLater(e2, throwsA(isA<PlatformException>()));
    expect(releasedSessions, <int>[22]);
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 3. unregister() clears _activeSessions after a settled acquire and invalidates mid-acquire responses.
    releasedSessions.clear();
    final settled = registry.acquireTexture(23, width: 640, height: 480);
    acquireCompleters[4].complete(<String, Object?>{'textureId': 203, 'width': 640, 'height': 480});
    expect((await settled)?.textureId, 203);
    registry.unregister(23);
    expect(registry.entryFor(23), isNull);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);

    final midUnreg = registry.acquireTexture(24, width: 640, height: 480);
    registry.unregister(24);
    acquireCompleters[5].complete(<String, Object?>{'textureId': 204, 'width': 640, 'height': 480});
    expect(await midUnreg, isNull);
    expect(registry.entryFor(24), isNull);
    expect(releasedSessions, <int>[24]);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 4. FIFO: earlier acquire resolves first, then dispose() runs before newer acquire fails.
    releasedSessions.clear();
    final d1 = registry.acquireTexture(25, width: 640, height: 480);
    final d2 = registry.acquireTexture(25, width: 1280, height: 720);
    acquireCompleters[6].complete(<String, Object?>{'textureId': 205, 'width': 640, 'height': 480});
    expect(await d1, isNull);
    expect(releasedSessions, isEmpty);

    registry.dispose();
    await Future<void>.delayed(Duration.zero);
    expect(releasedSessions, <int>[25]);
    expect(registry.debugUntrackedNativeSessionCount, 0);

    acquireCompleters[7].complete(null);
    expect(await d2, isNull);
    expect(releasedSessions, <int>[25]);
  });

  test('FIFO unregister during overlapping acquire releases untracked native texture and register() clears untracked state', () async {
    const channel = MethodChannel('io.github.nativeview.camera/web_fifo_unregister_and_register_test');
    final acquireCompleters = <Completer<Map<String, Object?>?>>[];
    final releasedSessions = <int>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        if (call.method == 'acquireTexture') {
          final c = Completer<Map<String, Object?>?>();
          acquireCompleters.add(c);
          return c.future;
        }
        if (call.method == 'releaseTexture') {
          final args = call.arguments as Map<Object?, Object?>;
          releasedSessions.add(args['sessionId'] as int);
          return null;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final registry = FlutterCameraTextureRegistry(channel: channel);
    addTearDown(registry.dispose);

    // 1. FIFO: f1 resolves -> unregister(s) -> f2 returns null => native texture released once, all counts 0.
    final n1 = registry.acquireTexture(31, width: 640, height: 480);
    final n2 = registry.acquireTexture(31, width: 1280, height: 720);
    acquireCompleters[0].complete(<String, Object?>{'textureId': 301, 'width': 640, 'height': 480});
    expect(await n1, isNull);
    expect(releasedSessions, isEmpty);
    expect(registry.debugUntrackedNativeSessionCount, 1);

    registry.unregister(31);
    expect(registry.debugUntrackedNativeSessionCount, 1);
    expect(releasedSessions, isEmpty);

    acquireCompleters[1].complete(null);
    expect(await n2, isNull);
    expect(releasedSessions, <int>[31]);
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 2. FIFO: f1 resolves -> unregister(s) -> f2 throws PlatformException => native texture released once, all counts 0.
    releasedSessions.clear();
    final t1 = registry.acquireTexture(32, width: 640, height: 480);
    final t2 = registry.acquireTexture(32, width: 1280, height: 720);
    acquireCompleters[2].complete(<String, Object?>{'textureId': 302, 'width': 640, 'height': 480});
    expect(await t1, isNull);
    expect(releasedSessions, isEmpty);
    expect(registry.debugUntrackedNativeSessionCount, 1);

    registry.unregister(32);
    expect(registry.debugUntrackedNativeSessionCount, 1);
    expect(releasedSessions, isEmpty);

    acquireCompleters[3].completeError(PlatformException(code: 'cam_err', message: 'boom'));
    await expectLater(t2, throwsA(isA<PlatformException>()));
    expect(releasedSessions, <int>[32]);
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 3. FIFO: f1 resolves -> releaseTexture(s) -> f2 returns null => native texture released once (no double release).
    releasedSessions.clear();
    final rel1 = registry.acquireTexture(33, width: 640, height: 480);
    final rel2 = registry.acquireTexture(33, width: 1280, height: 720);
    acquireCompleters[4].complete(<String, Object?>{'textureId': 303, 'width': 640, 'height': 480});
    expect(await rel1, isNull);
    expect(registry.debugUntrackedNativeSessionCount, 1);

    await registry.releaseTexture(33);
    expect(releasedSessions, <int>[33]);
    expect(registry.debugUntrackedNativeSessionCount, 0);

    acquireCompleters[5].complete(null);
    expect(await rel2, isNull);
    expect(releasedSessions, <int>[33]);
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.debugActiveSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    // 4. Direct register() clears an untracked native session before equality early-return.
    releasedSessions.clear();
    final r1 = registry.acquireTexture(34, width: 640, height: 480);
    final r2 = registry.acquireTexture(34, width: 1280, height: 720);
    acquireCompleters[6].complete(<String, Object?>{'textureId': 304, 'width': 640, 'height': 480});
    expect(await r1, isNull);
    expect(registry.debugUntrackedNativeSessionCount, 1);

    registry.register(const CameraTextureEntry(sessionId: 34, textureId: 304, width: 640, height: 480));
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.textureIdFor(34), 304);

    acquireCompleters[7].complete(null);
    expect(await r2, isNull);
    expect(releasedSessions, isEmpty);
    expect(registry.textureIdFor(34), 304);
    expect(registry.debugUntrackedNativeSessionCount, 0);
    expect(registry.debugAcquireGenCount, 0);
    expect(registry.debugInFlightAcquireCount, 0);

    await registry.releaseTexture(34);
    expect(releasedSessions, <int>[34]);
    expect(registry.length, 0);
    expect(registry.debugActiveSessionCount, 0);
  });
}
