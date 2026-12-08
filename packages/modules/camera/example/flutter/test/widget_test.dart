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

    await tester.tap(find.byKey(const Key('cam-btn-stop')));
    await tester.pumpAndSettle();
    expect(controller.activeTexture, isNull);
    expect(find.byType(Texture), findsNothing);
    expect(calls, contains('releaseTexture'));
  });
}
