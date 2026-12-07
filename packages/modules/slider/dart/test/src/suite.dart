import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class SliderCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) =>
      that(actual == expected, '$what: expected $expected, got $actual');

  void near(double actual, double expected, double eps, String what) =>
      that((actual - expected).abs() <= eps, '$what: expected ~$expected, got $actual');
}

void runSliderSuite(SliderCheck c) {
  c.eq(NvSliderTables.all.length, 1, 'NvSliderTables.all length');
  c.eq(SliderTable.key, constId('nv.slider'), 'SliderTable.key');
  c.eq(SliderTable.dense, false, 'SliderTable is sparse');
  c.eq(SliderTable.eventChange, 0, 'eventChange == 0');
  c.eq(SliderTable.eventCommit, 1, 'eventCommit == 1');
  c.eq(SliderTable.listenerChange, NvSliderEventSet.change, 'listenerChange matches event set');
  c.eq(SliderTable.listenerCommit, NvSliderEventSet.commit, 'listenerCommit matches event set');

  final row1 = Uint32List.fromList(SliderTable.defaults);
  final rowBytes = ByteData.sublistView(row1);
  rowBytes.setFloat32(SliderTable.value.word * 4, 42.5, Endian.little);
  rowBytes.setFloat32(SliderTable.min.word * 4, 10.0, Endian.little);
  rowBytes.setFloat32(SliderTable.max.word * 4, 90.0, Endian.little);
  rowBytes.setFloat32(SliderTable.step.word * 4, 2.5, Endian.little);
  row1[SliderTable.disabled.word] |= 1 << SliderTable.disabled.shift;
  row1[SliderTable.vertical.word] |= 1 << SliderTable.vertical.shift;
  row1[SliderTable.tint.word] |= 1 << SliderTable.tint.shift;
  row1[SliderTable.tint.valWord] = 0xFFEB6325;

  final words = Uint32List.fromList(<int>[
    ...SliderTable.defaults,
    ...row1,
  ]);
  final table = TableReader.sparse(
    key: SliderTable.key,
    slot: 22,
    words: SliderTable.words,
    rows: ByteData.sublistView(words),
    owners: const <int>[1, 2],
  );

  c.eq(table.f32(0, SliderTable.value), 0.0, 'default value');
  c.eq(table.f32(0, SliderTable.min), 0.0, 'default min');
  c.eq(table.f32(0, SliderTable.max), 100.0, 'default max');
  c.eq(table.boolean(0, SliderTable.disabled), false, 'default disabled');
  c.eq(table.boolean(0, SliderTable.vertical), false, 'default vertical');
  c.eq(table.optColor(0, SliderTable.tint), null, 'default tint null');

  c.eq(table.f32(1, SliderTable.value), 42.5, 'authored value');
  c.eq(table.f32(1, SliderTable.min), 10.0, 'authored min');
  c.eq(table.f32(1, SliderTable.max), 90.0, 'authored max');
  c.eq(table.f32(1, SliderTable.step), 2.5, 'authored step');
  c.eq(table.boolean(1, SliderTable.disabled), true, 'authored disabled');
  c.eq(table.boolean(1, SliderTable.vertical), true, 'authored vertical');

  // IEEE-754 f32 payload codec roundtrip, -0.0 canonicalization, & non-finite rejection.
  c.eq(decodeSliderValueBits(encodeSliderValueBits(37.25)), 37.25, 'f32 roundtrip');
  c.eq(encodeSliderValueBits(-0.0), 0, 'f32 canonicalizes -0.0 to +0.0 bits');
  c.eq(decodeSliderValueBits(encodeSliderValueBits(double.nan)), null, 'f32 rejects NaN');
  c.eq(decodeSliderValueBits(encodeSliderValueBits(double.infinity)), null, 'f32 rejects +inf');
  c.eq(decodeSliderValueBits(encodeSliderValueBits(double.negativeInfinity)), null, 'f32 rejects -inf');

  // Quantization & fraction parity with Rust.
  c.eq(quantizeSliderValue(23.0, 0.0, 100.0, 5.0), 25.0, 'step quantize');
  c.eq(quantizeSliderValue(10.0, 0.0, 10.0, 3.0), 10.0, 'non-dividing max reachable');
  c.eq(quantizeSliderValue(9.6, 0.0, 10.0, 3.0), 10.0, 'near-max non-dividing snaps to max');
  c.eq(quantizeSliderValue(9.99, 0.0, 10.0, 3.0), 10.0, 'very-near-max non-dividing snaps to max');
  c.eq(quantizeSliderValue(9.4, 0.0, 10.0, 3.0), 9.0, 'closer to last grid stays on grid');
  c.eq(quantizeSliderValue(1.5, 0.0, 10.0, 1.0), 2.0, 'half-away-from-zero odd');
  c.eq(quantizeSliderValue(2.5, 0.0, 10.0, 1.0), 3.0, 'half-away-from-zero even');
  c.eq(quantizeSliderValue(23.0, 100.0, 0.0, 5.0), 25.0, 'inverted bounds quantize');
  c.eq(quantizeSliderValue(double.nan, 10.0, 50.0, 5.0), 10.0, 'NaN value snaps to lo');
  c.eq(quantizeSliderValue(25.0, double.nan, 50.0, 5.0), 0.0, 'NaN bound snaps to 0');
  c.near(sliderFraction(50.0, 0.0, 100.0), 0.5, 1e-6, 'fraction midpoint');
  c.near(sliderFraction(50.0, 100.0, 0.0), 0.5, 1e-6, 'fraction inverted');
  c.eq(sliderFraction(50.0, 10.0, 10.0), 0.0, 'fraction zero-span');
  c.eq(sliderDivisions(0.0, 100.0, 10.0), 10, 'divisible steps -> divisions');
  c.eq(sliderDivisions(0.0, 10.0, 3.0), null, 'non-dividing steps -> null divisions');

  final st = resolveSliderStyle(disabled: true);
  c.eq(st.activeRgba, NvSliderPolicy.sliderFillRgba, 'policy fill');
  c.eq(st.trackRgba, NvSliderPolicy.sliderTrackRgba, 'policy track');
  c.eq(st.opacity, nvSliderDisabledOpacity, 'disabled opacity');
  c.eq(resolveSliderStyle(explicitOpacity: -0.5).opacity, 0.0, 'negative opacity clamped');
}
