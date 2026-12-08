import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_time_picker_dart/nativeview_time_picker_dart.dart';

final class TimePickerCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void eq(Object? actual, Object? expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }

  void ok(bool cond, String label) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected true');
    }
  }
}

void runTimePickerSuite(TimePickerCheck c) {
  c.eq(TimePickerTable.key, Key64.of('nv.time_picker'), 'table key');
  c.eq(TimePickerTable.eventChange, 0, 'event change');

  c.eq(packTime(0, 0, 0), 0, 'pack midnight');
  c.eq(packTime(23, 59, 59), nvMaxTimeSeconds, 'pack max');
  c.eq(packTime(24, 0, 0), null, 'pack invalid hour');
  c.eq(packTime(12, 60, 0), null, 'pack invalid minute');
  c.eq(unpackTime(nvTimeNone), null, 'unpack none');
  c.eq(unpackTime(52245), (hour: 14, minute: 30, second: 45), 'unpack valid');

  c.eq(normalizeStepSeconds(0), 60, 'normalize step 0');
  c.eq(showsSeconds(0), false, 'showsSeconds(0)');
  c.eq(showsSeconds(60), false, 'showsSeconds(60)');
  c.eq(showsSeconds(15), true, 'showsSeconds(15)');
  c.eq(showsSeconds(90), true, 'showsSeconds(90)');

  c.eq(normalizeTimeBounds(61200, 32400), (min: 32400, max: 61200), 'swap bounds');
  c.eq(clampTime(0, 32400, 61200), 32400, 'clamp min');
  c.eq(clampTime(80000, 32400, 61200), 61200, 'clamp max');
  c.eq(clampTime(nvTimeNone, 32400, 61200), nvTimeNone, 'clamp none');

  c.eq(stepTimeSeconds(nvTimeNone, 32400, 61200, 60, 1), 32400, 'step from none');
  c.eq(stepTimeSeconds(32400, 32400, 61200, 60, -1), null, 'step below min');
  c.eq(stepTimeSeconds(61200, 32400, 61200, 60, 1), null, 'step above max');
  c.eq(stepTimeSeconds(61170, 32400, 61200, 60, 1), 61200, 'step clamps to max');

  c.eq(formatIsoTime(52200), '14:30', 'iso hh:mm');
  c.eq(formatIsoTime(52245, includeSeconds: true), '14:30:45', 'iso hh:mm:ss');
  c.eq(parseIsoTime('14:30'), 52200, 'parse hh:mm');
  c.eq(parseIsoTime('14:30:45'), 52245, 'parse hh:mm:ss');
  c.eq(parseIsoTime('24:00'), null, 'parse invalid');

  c.eq(formatDisplayTime(0, use24h: false), '12:00 AM', 'display 12h midnight');
  c.eq(formatDisplayTime(0, use24h: true), '00:00', 'display 24h midnight');
  c.eq(formatDisplayTime(3905, use24h: false, includeSeconds: true), '1:05:05 AM', 'display 12h secs');
  c.eq(formatDisplayTime(43200, use24h: false), '12:00 PM', 'display noon');
  c.eq(formatDisplayTime(52245, use24h: false, includeSeconds: true), '2:30:45 PM', 'display pm secs');
  c.eq(formatDisplayTime(nvMaxTimeSeconds, use24h: true, includeSeconds: true), '23:59:59', 'display 24h max');
  c.eq(formatDisplayTime(nvTimeNone, use24h: true), null, 'display none');

  c.eq(encodeTimePayload(0), 0, 'encode 0');
  c.eq(encodeTimePayload(nvTimeNone), nvTimePayloadNone, 'encode none');
  c.eq(decodeTimePayload(nvTimePayloadNone), nvTimeNone, 'decode none');
  c.eq(decodeTimePayload(52200), 52200, 'decode valid');
  c.eq(decodeTimePayload(90000), null, 'decode corrupt');

  final light = resolveTimePickerStyle(dark: false);
  final dark = resolveTimePickerStyle(dark: true, disabled: true);
  c.eq(light.surfaceRgba, NvTimePickerPolicy.timePickerSurfaceRgba[0], 'light surface');
  c.eq(dark.surfaceRgba, NvTimePickerPolicy.timePickerSurfaceRgba[1], 'dark surface');
  c.eq(dark.opacity, nvTimePickerDisabledOpacity, 'disabled opacity');

  final bare = NvLeafMeasureInput(
    availWidthKind: nvAvailSpaceMaxContent,
    availHeightKind: nvAvailSpaceMaxContent,
  );
  final sz = measureTimePickerLeaf(bare);
  c.ok(sz != null, 'measureTimePickerLeaf non-null');
  c.eq(sz?.width, nvTimePickerDefaultWidth, 'measure width');
  c.eq(sz?.height, nvTimePickerDefaultHeight, 'measure height');

  final minIn = NvLeafMeasureInput(
    availWidthKind: nvAvailSpaceMinContent,
    availHeightKind: nvAvailSpaceMaxContent,
  );
  c.eq(measureTimePickerLeaf(minIn)?.width, nvTimePickerMinWidth, 'measure minWidth');

  final withKids = NvLeafMeasureInput(flags: nvLeafMeasureHasVisualChildren);
  c.eq(measureTimePickerLeaf(withKids), null, 'defer when visual children exist');
}
