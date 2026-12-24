import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';

void main() {
  testWidgets('NvGauge renders circular and linear styles with semantics', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: Column(
          children: [
            SizedBox(
              width: 96,
              height: 96,
              child: NvGauge(
                value: 72,
                min: 0,
                max: 100,
                style: NvGaugeStyle.circularCapacity,
                label: 'Battery',
                valueText: '72%',
                tint: Color(0xFF34C759),
              ),
            ),
            SizedBox(
              width: 200,
              height: 16,
              child: NvGauge(
                value: 0.45,
                style: NvGaugeStyle.linear,
                label: 'CPU',
              ),
            ),
          ],
        ),
      ),
    );

    expect(find.byType(NvGauge), findsNWidgets(2));
    expect(find.bySemanticsLabel('Battery'), findsOneWidget);
    expect(find.bySemanticsLabel('CPU'), findsOneWidget);

    final first = tester.widget<NvGauge>(find.byType(NvGauge).first);
    expect(first.normalizedFraction, closeTo(0.72, 1e-6));
  });

  testWidgets('NvGauge handles degenerate and non-finite inputs safely', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 80,
          height: 80,
          child: NvGauge(
            value: double.nan,
            min: 10,
            max: 5,
            style: NvGaugeStyle.circular,
          ),
        ),
      ),
    );

    final widget = tester.widget<NvGauge>(find.byType(NvGauge));
    expect(widget.normalizedFraction, 0.0);
  });
}
