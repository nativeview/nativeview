import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_camera_flutter/nativeview_camera_flutter.dart';

void main() {
  testWidgets('standalone NvCameraPreview renders placeholder until texture registers, then renders Texture', (tester) async {
    final registry = FlutterCameraTextureRegistry();
    addTearDown(registry.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 320,
          height: 240,
          child: NvCameraPreview(
            registry: registry,
            sessionId: 7,
            fit: NvCameraResizeMode.cover,
            mirror: NvCameraMirrorMode.always,
            placeholder: const Text('Waiting for camera'),
          ),
        ),
      ),
    );

    expect(find.text('Waiting for camera'), findsOneWidget);
    expect(find.byType(Texture), findsNothing);

    registry.registerTexture(
      7,
      const CameraTextureEntry(
        textureId: 42,
        width: 1920,
        height: 1080,
        orientationDeg: 0,
        isMirrored: false,
      ),
    );
    await tester.pump();

    expect(find.text('Waiting for camera'), findsNothing);
    final texture = tester.widget<Texture>(find.byType(Texture));
    expect(texture.textureId, 42);

    registry.unregisterTexture(7);
    await tester.pump();
    expect(find.text('Waiting for camera'), findsOneWidget);
  });
}
