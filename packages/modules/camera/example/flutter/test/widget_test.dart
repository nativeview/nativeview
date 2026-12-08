import 'dart:async';

import 'package:camera_showcase_flutter/main.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_camera_flutter/web.dart';

Future<void> _tapKey(WidgetTester tester, String key) async {
  final finder = find.byKey(Key(key));
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('renders interactive showcase, cycles preview controls, and exercises camera policy', (tester) async {
    final controller = CameraShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(CameraShowcaseApp(controller: controller));
    expect(find.text('NV Camera Flutter Showcase'), findsOneWidget);
    expect(find.byKey(const Key('cam-preview-viewport')), findsOneWidget);

    // Start local session (no native plugin attached in headless widget test) -> geometry preview.
    await tester.tap(find.byKey(const Key('cam-btn-start')));
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    await tester.pumpAndSettle();
    expect(controller.isSessionActive, isTrue);
    expect(controller.sessionId, 1);
    expect(controller.registry.entryFor(1), isNotNull);

    // Cycle fit, mirror, orientation, and sampling controls through CameraTextureLayerPainter helpers.
    for (final k in const <String>[
      'cam-btn-fit',
      'cam-btn-mirror',
      'cam-btn-orientation',
      'cam-btn-sampling',
    ]) {
      await _tapKey(tester, k);
    }

    expect(find.text('Fit: Contain'), findsOneWidget);
    expect(find.text('Mirror: Always'), findsOneWidget);
    expect(find.text('Orient: Portrait'), findsOneWidget);
    expect(find.text('Sampling: High'), findsOneWidget);
    expect(controller.effectiveMirrored, isTrue);
    expect(controller.effectiveFilterQuality, FilterQuality.high);

    // Zoom & EV clamping honor active device bounds (Back Wide maxZoom = 10.0, maxEv = 3.0).
    await _tapKey(tester, 'cam-btn-zoom-20');
    await _tapKey(tester, 'cam-btn-ev-pos');
    await _tapKey(tester, 'cam-btn-wb-daylight');
    expect(controller.zoom, closeTo(10.0, 1e-6));
    expect(controller.exposureEv, closeTo(3.0, 1e-6));
    expect(controller.wbMode, CameraWhiteBalanceMode.manual);
    expect(controller.wbTemperatureK, closeTo(5600.0, 1e-6));

    // Switch to Front TrueDepth (maxZoom = 2.0, supportsWbGains = false) and verify clamping & WB rejection.
    await tester.tap(find.byKey(const Key('cam-btn-switch-device')));
    await tester.pumpAndSettle();
    expect(controller.activeDevice.id, 'front-truedepth');
    expect(controller.zoom, closeTo(2.0, 1e-6));
    expect(controller.exposureEv, closeTo(2.0, 1e-6));

    await _tapKey(tester, 'cam-btn-wb-daylight');
    expect(controller.lastPolicyReport, contains('WB rejected'));

    // Policy probe consumes generated NvCameraPolicy thresholds.
    await _tapKey(tester, 'cam-btn-policy-probe');
    expect(controller.lastPolicyReport, contains('lowDiskStart=false'));
    expect(controller.lastPolicyReport, contains('lowDiskStop=true'));
    expect(controller.snapshotQuality, NvCameraPolicy.cameraDefaultSnapshotQuality);

    // Stop session cleanly removes texture entry.
    await _tapKey(tester, 'cam-btn-stop');
    expect(controller.isSessionActive, isFalse);
    expect(controller.registry.length, 0);
  });

  testWidgets('acquires and releases native Flutter Texture via MethodChannel', (tester) async {
    const channel = MethodChannel('io.github.nativeview.camera/test_showcase');
    final calls = <String>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        calls.add(call.method);
        if (call.method == 'acquireTexture') {
          return <String, Object?>{
            'textureId': 42,
            'width': 1920,
            'height': 1080,
            'orientationDeg': 90,
            'isMirrored': false,
          };
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final controller = CameraShowcaseController(channel: channel);
    addTearDown(controller.dispose);

    await tester.pumpWidget(CameraShowcaseApp(controller: controller));
    await tester.tap(find.byKey(const Key('cam-btn-start')));
    await tester.pumpAndSettle();

    expect(controller.nativePluginAvailable, isTrue);
    expect(controller.activeTexture?.textureId, 42);
    expect(find.byType(Texture), findsOneWidget);
    expect(calls, contains('acquireTexture'));

    // Toggling mirror updates the Transform wrapping the live native Texture widget.
    final initialMatrix = tester.widget<Transform>(find.byKey(const Key('cam-preview-transform'))).transform.clone();
    await _tapKey(tester, 'cam-btn-mirror');
    final mirroredMatrix = tester.widget<Transform>(find.byKey(const Key('cam-preview-transform'))).transform;
    expect(mirroredMatrix, isNot(equals(initialMatrix)));

    await _tapKey(tester, 'cam-btn-stop');
    expect(controller.activeTexture, isNull);
    expect(find.byType(Texture), findsNothing);
    expect(calls, contains('releaseTexture'));
  });

  test('guards empty devices, concurrent start/stop races, PlatformException, and dispose mid-acquire', () async {
    expect(() => CameraShowcaseController(devices: const <CameraDeviceInfo>[]), throwsArgumentError);

    const channel = MethodChannel('io.github.nativeview.camera/test_showcase_lifecycle');
    final pendingAcquires = <int, Completer<Map<String, Object?>>>{};
    final releasedSessions = <int>[];
    var failNextRelease = false;
    var failNextAcquire = false;

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        final args = (call.arguments as Map<Object?, Object?>?) ?? const <Object?, Object?>{};
        final sid = args['sessionId'] as int? ?? 0;
        if (call.method == 'acquireTexture') {
          if (failNextAcquire) {
            failNextAcquire = false;
            throw PlatformException(code: 'NV_CAMERA_BUSY', message: 'busy');
          }
          final c = Completer<Map<String, Object?>>();
          pendingAcquires[sid] = c;
          return c.future;
        }
        if (call.method == 'releaseTexture') {
          releasedSessions.add(sid);
          if (failNextRelease) {
            failNextRelease = false;
            throw PlatformException(code: 'NV_RELEASE_ERR', message: 'channel failure');
          }
          return null;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    // 1. Overlapping startSession() calls must release the stale first acquisition.
    final c1 = CameraShowcaseController(channel: channel);
    final f1 = c1.startSession();
    final f2 = c1.startSession();
    pendingAcquires[1]!.complete(<String, Object?>{'textureId': 101, 'width': 1280, 'height': 720});
    pendingAcquires[2]!.complete(<String, Object?>{'textureId': 102, 'width': 1280, 'height': 720});
    await Future.wait(<Future<void>>[f1, f2]);
    expect(c1.sessionId, 2);
    expect(c1.activeTexture?.textureId, 102);
    expect(releasedSessions, contains(1));

    // 2. PlatformException on releaseTexture during stopSession() is caught and logged cleanly.
    failNextRelease = true;
    await c1.stopSession();
    expect(c1.isSessionActive, isFalse);
    expect(c1.events.any((e) => e.contains('Plugin release error')), isTrue);

    // 3. stopSession() during an in-flight startSession() cancels activation and releases late texture.
    final f3 = c1.startSession();
    await c1.stopSession();
    pendingAcquires[3]!.complete(<String, Object?>{'textureId': 103, 'width': 1280, 'height': 720});
    await f3;
    expect(c1.isSessionActive, isFalse);
    expect(releasedSessions, contains(3));

    // 4. PlatformException on acquireTexture falls back to geometry preview cleanly.
    failNextAcquire = true;
    await c1.startSession();
    expect(c1.isSessionActive, isTrue);
    expect(c1.nativePluginAvailable, isFalse);
    expect(c1.events.any((e) => e.contains('Plugin channel error')), isTrue);

    // 5. dispose() while active releases the active session without throwing FlutterError.
    final activeSid = c1.sessionId;
    c1.dispose();
    await Future<void>.delayed(Duration.zero);
    expect(releasedSessions, contains(activeSid));

    // 6. dispose() while acquireTexture is in-flight releases the late texture without throwing.
    pendingAcquires.clear();
    releasedSessions.clear();
    final c2 = CameraShowcaseController(channel: channel);
    final pendingStart = c2.startSession();
    c2.dispose();
    pendingAcquires[1]!.complete(<String, Object?>{'textureId': 201, 'width': 1280, 'height': 720});
    await pendingStart;
    expect(releasedSessions, <int>[1]);
  });

  test('switchDevice while startSession is awaiting acquireTexture syncs geometry to new activeDevice', () async {
    const channel = MethodChannel('io.github.nativeview.camera/test_showcase_switch_race');
    final acquireCompleter = Completer<Map<String, Object?>>();

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async {
        if (call.method == 'acquireTexture') {
          return acquireCompleter.future;
        }
        return null;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    final controller = CameraShowcaseController(channel: channel);
    addTearDown(controller.dispose);
    expect(controller.activeDevice.id, 'back-wide');

    final startFuture = controller.startSession();
    // Switch to front-truedepth (orientationDeg=270, front/mirrored) while acquireTexture is still awaiting.
    controller.switchDevice();
    expect(controller.activeDevice.id, 'front-truedepth');

    acquireCompleter.complete(<String, Object?>{
      'textureId': 303,
      'width': 1920,
      'height': 1080,
      'orientationDeg': 90,
      'isMirrored': false,
    });
    await startFuture;

    expect(controller.isSessionActive, isTrue);
    expect(controller.activeTexture?.textureId, 303);
    expect(controller.activeTexture?.width, 1920);
    expect(controller.activeTexture?.height, 1080);
    expect(controller.activeTexture?.orientationDeg, 270);
    expect(controller.activeTexture?.isMirrored, isTrue);
    expect(controller.effectiveRotationDeg, 270);
    expect(controller.effectiveMirrored, isTrue);
  });
}
