import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

void main() {
  testWidgets('NvSnapScrollPhysics snaps horizontal carousel to item center and honors Always stop', (tester) async {
    final controller = ScrollController();
    addTearDown(controller.dispose);
    const items = <NvItemSnapSpan>[
      (start: 0.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.normal, index: 0),
      (start: 200.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.always, index: 1),
      (start: 400.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.normal, index: 2),
      (start: 600.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.normal, index: 3),
    ];

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: SizedBox(
            width: 300,
            height: 150,
            child: SingleChildScrollView(
              controller: controller,
              scrollDirection: Axis.horizontal,
              physics: const NvSnapScrollPhysics(
                items: items,
                strictness: NvScrollSnapStrictness.mandatory,
                parent: BouncingScrollPhysics(),
              ),
              child: const Row(
                children: [
                  SizedBox(width: 200, height: 150),
                  SizedBox(width: 200, height: 150),
                  SizedBox(width: 200, height: 150),
                  SizedBox(width: 200, height: 150),
                ],
              ),
            ),
          ),
        ),
      ),
    );

    // Fast fling starting at 0, releasing at ~80 (< card 1 target 150) with high velocity toward card 3
    // must stop on card 1 (center target = 300 - 150 = 150) due to ScrollSnapStop.always.
    await tester.fling(find.byType(SingleChildScrollView), const Offset(-80, 0), 2500);
    await tester.pumpAndSettle();
    expect(controller.offset, closeTo(150.0, 1.5));
  });
}
