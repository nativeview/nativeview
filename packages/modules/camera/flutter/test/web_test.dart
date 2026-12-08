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
}
