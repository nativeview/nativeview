import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';

void main() {
  testWidgets('standalone NvDateText renders countdown and exposes semantics without scene controller',
      (tester) async {
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 160,
          height: 36,
          child: NvDateText.fixedNow(
            epochSeconds: 1030,
            startEpochS: 1000,
            targetEpochS: 1095,
            mode: NvDateTextMode.boundedCountdown,
            fallback: '0:00',
          ),
        ),
      ),
    );
    expect(find.byType(NvDateText), findsOneWidget);
    expect(find.bySemanticsLabel('1:05'), findsOneWidget);
  });

  testWidgets('NvDateText.epochMs converts milliseconds and handles static UTC date mode', (tester) async {
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 160,
          height: 36,
          child: NvDateText.epochMs(
            targetEpochMs: 1709215509000,
            mode: NvDateTextMode.date,
          ),
        ),
      ),
    );
    expect(find.bySemanticsLabel('2024-02-29'), findsOneWidget);
  });
}
