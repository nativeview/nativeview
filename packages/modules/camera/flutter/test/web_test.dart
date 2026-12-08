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
}
