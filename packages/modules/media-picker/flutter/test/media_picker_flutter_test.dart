import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_media_picker_flutter/nativeview_media_picker_flutter.dart';

void main() {
  testWidgets('NativeMediaPickerView renders rounded fallback when unbound', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 320,
          height: 240,
          child: NativeMediaPickerView(pickerId: 0, borderRadiusDp: 20),
        ),
      ),
    );
    expect(find.text('Drop photos or tap to pick'), findsOneWidget);
    final clip = tester.widget<ClipRRect>(find.byType(ClipRRect));
    expect(clip.borderRadius, BorderRadius.circular(20));
  });
}
