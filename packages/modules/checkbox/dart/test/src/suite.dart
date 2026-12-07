import 'dart:typed_data';

import 'package:nativeview_checkbox_dart/nativeview_checkbox_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class CheckboxCheck {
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
}

void runCheckboxSuite(CheckboxCheck c) {
  c.eq(NvCheckboxTables.all.length, 1, 'NvCheckboxTables.all length');
  c.eq(CheckboxTable.key, constId('nv.checkbox'), 'CheckboxTable.key');
  c.eq(CheckboxTable.dense, false, 'CheckboxTable is sparse');
  c.eq(NvCheckboxState.unchecked, 0, 'unchecked == 0');
  c.eq(NvCheckboxState.checked, 1, 'checked == 1');
  c.eq(NvCheckboxState.indeterminate, 2, 'indeterminate == 2');

  final row1 = List<int>.filled(CheckboxTable.words, 0);
  row1[CheckboxTable.state.word] |= NvCheckboxState.indeterminate << CheckboxTable.state.shift;
  row1[CheckboxTable.disabled.word] |= 1 << CheckboxTable.disabled.shift;
  row1[CheckboxTable.tint.word] |= 1 << CheckboxTable.tint.shift;
  row1[CheckboxTable.tint.valWord] = 0xFF81B910;
  final words = Uint32List.fromList(<int>[
    ...CheckboxTable.defaults,
    ...row1,
  ]);
  final table = TableReader.sparse(
    key: CheckboxTable.key,
    slot: 21,
    words: CheckboxTable.words,
    rows: ByteData.sublistView(words),
    owners: const <int>[1, 2],
  );

  c.eq(table.enumValue(0, CheckboxTable.state), NvCheckboxState.unchecked, 'default state');
  c.eq(table.boolean(0, CheckboxTable.disabled), false, 'default disabled');
  c.eq(table.optColor(0, CheckboxTable.tint), null, 'default tint null');

  c.eq(table.enumValue(1, CheckboxTable.state), NvCheckboxState.indeterminate, 'authored state');
  c.eq(table.boolean(1, CheckboxTable.disabled), true, 'authored disabled');
  final tint = table.optColor(1, CheckboxTable.tint);
  c.that(tint != null, 'authored tint present');
  if (tint != null) {
    c.eq(tint.r, 0x10, 'tint.r');
    c.eq(tint.g, 0xB9, 'tint.g');
    c.eq(tint.b, 0x81, 'tint.b');
    c.eq(tint.a, 0xFF, 'tint.a');
  }

  c.eq(clampCheckboxState(99), NvCheckboxState.unchecked, 'clamp invalid state');
  c.eq(checkboxStateToTriBool(NvCheckboxState.unchecked), false, 'triBool unchecked');
  c.eq(checkboxStateToTriBool(NvCheckboxState.checked), true, 'triBool checked');
  c.eq(checkboxStateToTriBool(NvCheckboxState.indeterminate), null, 'triBool indeterminate');
  c.eq(checkboxToggledState(NvCheckboxState.unchecked), NvCheckboxState.checked, 'toggle unchecked');
  c.eq(checkboxToggledState(NvCheckboxState.indeterminate), NvCheckboxState.checked, 'toggle indet');
  c.eq(checkboxToggledState(NvCheckboxState.checked), NvCheckboxState.unchecked, 'toggle checked');

  final defStyle = resolveCheckboxStyle();
  c.eq(defStyle.accentRgba, NvCheckboxPolicy.checkboxAccentRgba, 'policy accent');
  c.eq(defStyle.borderRgba, NvCheckboxPolicy.checkboxBorderRgba, 'policy border');
  c.eq(defStyle.radius, NvCheckboxPolicy.checkboxRadiusPx.toDouble(), 'policy radius');
  c.eq(defStyle.opacity, 1.0, 'default opacity');

  final disStyle = resolveCheckboxStyle(disabled: true);
  c.eq(disStyle.opacity, nvCheckboxDisabledOpacity, 'disabled opacity');
  c.eq(disStyle.hasExplicitOpacity, false, 'implicit disabled opacity');

  final expStyle = resolveCheckboxStyle(disabled: true, explicitOpacity: -0.25);
  c.eq(expStyle.opacity, 0.0, 'negative explicit opacity clamps to 0');
  c.eq(expStyle.hasExplicitOpacity, true, 'explicit opacity flag');

  // Explicit border_radius: 0.0 is preserved when requested or paired with Visual bg/border.
  c.eq(
    resolveCheckboxStyle(visBackgroundRgba: 0xFFFFFFFF, visBorderRadius: 0.0).radius,
    0.0,
    'visual background with border_radius=0 stays square',
  );
  c.eq(
    resolveCheckboxStyle(hasExplicitBorderRadius: true, visBorderRadius: 0.0).radius,
    0.0,
    'explicit border_radius=0 stays square',
  );
  c.eq(
    resolveCheckboxStyle(explicitOpacity: 0.5, visBorderRadius: 0.0).radius,
    NvCheckboxPolicy.checkboxRadiusPx.toDouble(),
    'opacity-only visual row keeps policy radius',
  );
}
