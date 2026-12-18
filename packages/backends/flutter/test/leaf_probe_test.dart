import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

NvLeafMeasureInput _input({
  int flags = 0,
  int availWidthKind = nvAvailSpaceMaxContent,
  double availWidth = double.nan,
  double knownHeight = double.nan,
  double borderWidth = 0.0,
}) =>
    NvLeafMeasureInput(
      flags: flags,
      availWidthKind: availWidthKind,
      availHeightKind: nvAvailSpaceMaxContent,
      availWidth: availWidth,
      knownHeight: knownHeight,
      borderWidth: borderWidth,
    );

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('nvProbeWidgetSize lays the control out offscreen at its natural size, rounded up', () {
    expect(nvProbeWidgetSize(const SizedBox(width: 10.2, height: 20.0)), const Size(11.0, 20.0));
    // Loose constraints: the control shrink-wraps its content instead of filling a parent.
    expect(
      nvProbeWidgetSize(const Align(alignment: Alignment.centerLeft, child: SizedBox(width: 30, height: 12))),
      const Size(30.0, 12.0),
    );
    // Text takes the probe's MediaQuery / Directionality (FlutterTest font: glyph = font size).
    expect(nvProbeWidgetSize(const Text('abcd', style: TextStyle(fontSize: 10.0))), const Size(40.0, 10.0));
    // No size: nothing to measure.
    expect(nvProbeWidgetSize(const SizedBox.shrink()), isNull);
    expect(nvProbeWidgetSize(const SizedBox(width: 10.0, height: 0.0)), isNull);
  });

  testWidgets('nvProbeWidgetSize works from a frame callback and from inside a running layout', (tester) async {
    // Runtime ticks (and so leaf measurers) run in a transient frame callback.
    Size? fromFrame;
    tester.binding.scheduleFrameCallback((_) => fromFrame = nvProbeWidgetSize(const SizedBox(width: 12, height: 7)));
    // A probe nested in the app's own build / layout pass uses its own owners.
    Size? fromLayout;
    await tester.pumpWidget(LayoutBuilder(builder: (context, constraints) {
      fromLayout = nvProbeWidgetSize(const Text('ab', textDirection: TextDirection.ltr, style: TextStyle(fontSize: 9)));
      return const SizedBox();
    }));
    expect(fromFrame, const Size(12.0, 7.0));
    expect(fromLayout, const Size(18.0, 9.0));
    expect(tester.takeException(), isNull);
  });

  test('NvNativeLeafProbe falls back at the policy height, then at the last natural height', () {
    final probe = NvNativeLeafProbe(defaultHeight: 36.0);
    final fallbacks = <double>[];
    NvLeafMeasureSize? fallback(double h) {
      fallbacks.add(h);
      return NvLeafMeasureSize(1.0, h);
    }

    // No natural size yet: the content measure runs at the policy height.
    expect(
      probe.measure(_input(), key: 'empty', build: () => const SizedBox.shrink(), minWidth: (w) => w, fallback: fallback),
      const NvLeafMeasureSize(1.0, 36.0),
    );
    // A natural size sizes the leaf and becomes the fallback height.
    expect(
      probe.measure(_input(),
          key: 'a', build: () => const SizedBox(width: 80, height: 22), minWidth: (w) => w, fallback: fallback),
      const NvLeafMeasureSize(80.0, 22.0),
    );
    expect(probe.fallbackHeight, 22.0);
    expect(
      probe.measure(_input(), key: 'empty', build: () => const SizedBox.shrink(), minWidth: (w) => w, fallback: fallback),
      const NvLeafMeasureSize(1.0, 22.0),
    );
    expect(fallbacks, <double>[36.0, 22.0]);
  });

  test('NvNativeLeafProbe clamps like measureClampedBox and fails closed for visual children', () {
    final probe = NvNativeLeafProbe(defaultHeight: 36.0);
    Widget build() => const SizedBox(width: 120, height: 30);
    NvLeafMeasureSize? fallback(double h) => fail('fallback must not run with a natural size');

    // Authored border is part of the natural border box: the content box excludes it.
    expect(probe.measure(_input(borderWidth: 2.0), key: 'k', build: build, minWidth: (_) => 50.0, fallback: fallback),
        const NvLeafMeasureSize(116.0, 26.0));
    // Min-content uses minWidth(naturalWidth).
    double? seen;
    expect(
      probe.measure(_input(availWidthKind: nvAvailSpaceMinContent),
          key: 'k', build: build, minWidth: (w) => (seen = w) / 4.0, fallback: fallback),
      const NvLeafMeasureSize(30.0, 30.0),
    );
    expect(seen, 120.0);
    // A definite width clamps; a known height wins.
    expect(
      probe.measure(_input(availWidthKind: nvAvailSpaceDefinite, availWidth: 90.0, knownHeight: 44.0),
          key: 'k', build: build, minWidth: (_) => 0.0, fallback: fallback),
      const NvLeafMeasureSize(90.0, 44.0),
    );
    // Visual children: defer without laying the control out.
    expect(
      probe.measure(_input(flags: nvLeafMeasureHasVisualChildren),
          key: 'k', build: () => fail('must not build'), minWidth: (_) => 0.0, fallback: fallback),
      isNull,
    );
  });

  test('NvNativeLeafProbe memoizes natural sizes per key and drops the oldest past its capacity', () {
    final probe = NvNativeLeafProbe(defaultHeight: 36.0, cacheCapacity: 2);
    var builds = 0;
    Widget Function() build(double w) => () {
          builds++;
          return SizedBox(width: w, height: 10.0);
        };

    expect(probe.naturalSize('a', build(10.0)), const Size(10.0, 10.0));
    expect(probe.naturalSize('a', build(99.0)), const Size(10.0, 10.0));
    expect(builds, 1);
    probe.naturalSize('b', build(20.0));
    probe.naturalSize('a', build(99.0)); // refreshes 'a': 'b' is now the oldest
    probe.naturalSize('c', build(30.0)); // evicts 'b'
    expect(builds, 3);
    expect(probe.naturalSize('a', build(99.0)), const Size(10.0, 10.0));
    expect(probe.naturalSize('b', build(21.0)), const Size(21.0, 10.0));
    expect(builds, 4);
  });
}
