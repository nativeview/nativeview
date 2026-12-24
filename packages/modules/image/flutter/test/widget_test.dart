import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

// 1x1 opaque red PNG.
final Uint8List _redPng = Uint8List.fromList(<int>[
  0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
  0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
  0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
  0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
  0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
]);

void main() {
  testWidgets('standalone NvImage.bytes renders and exposes image semantics without scene controller',
      (tester) async {
    final cache = NvSceneImageCache();
    addTearDown(cache.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 64,
          height: 64,
          child: NvImage.bytes(
            _redPng,
            alt: 'Red pixel',
            fit: NvImageFit.contain,
            sampling: NvImageSampling.nearest,
            cache: cache,
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(NvImage), findsOneWidget);
    expect(find.bySemanticsLabel('Red pixel'), findsOneWidget);
  });
}
