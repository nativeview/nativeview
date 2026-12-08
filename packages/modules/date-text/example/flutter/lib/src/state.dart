/// Immutable state, mode metadata, timestamp presets, and UTC reference epochs for the web-safe
/// Flutter DateText showcase matching `packages/modules/date-text/example/src/state.rs`.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Default deterministic reference epoch (`2024-02-29T14:05:09Z` — leap day UTC).
const int epochLeapDay2024 = 1709215509;

/// Future reference epoch (`2030-06-21T12:00:00Z`).
const int epochSolstice2030 = 1908273600;

/// Pre-Unix-epoch reference timestamp (`1969-12-31T23:59:59Z`).
const int epochPre1970 = -1;

/// Step applied by the `-60s` / `+60s` interactive target nudge controls.
const int dateTextNudgeStepS = 60;

/// High-contrast cyan glyph color matching `STAGE_TEXT_COLOR` in `date-text/example/src/app.rs`.
final int dateTextStageTextColorRgba = _rgba(56, 189, 248);

/// Light slate glyph color used by the 6-mode live comparison strip cards.
final int dateTextCompareTextColorRgba = _rgba(226, 232, 240);

/// All 6 [NvDateTextMode] variants selectable in the showcase toolbar.
enum DateTextModeOption {
  timer(
    NvDateTextMode.timer,
    'Timer',
    'timer',
    'mode-btn-timer',
    'compare-date-text-timer',
    'Elapsed stopwatch or unsigned distance to/from target',
  ),
  boundedCountdown(
    NvDateTextMode.boundedCountdown,
    'Countdown',
    'bounded_countdown',
    'mode-btn-bounded-countdown',
    'compare-date-text-bounded-countdown',
    'Countdown clamped to 0:00 once target is reached',
  ),
  relative(
    NvDateTextMode.relative,
    'Relative',
    'relative',
    'mode-btn-relative',
    'compare-date-text-relative',
    'Unsigned compact relative duration (s / m / h / d)',
  ),
  offset(
    NvDateTextMode.offset,
    'Offset',
    'offset',
    'mode-btn-offset',
    'compare-date-text-offset',
    'Signed relative offset (+future / -past / now)',
  ),
  time(
    NvDateTextMode.time,
    'UTC Time',
    'time',
    'mode-btn-time',
    'compare-date-text-time',
    'Static UTC wall-clock time (HH:MM)',
  ),
  date(
    NvDateTextMode.date,
    'UTC Date',
    'date',
    'mode-btn-date',
    'compare-date-text-date',
    'Static UTC calendar date (YYYY-MM-DD)',
  );

  const DateTextModeOption(
    this.wireValue,
    this.label,
    this.wireName,
    this.keyName,
    this.compareKeyName,
    this.subtitle,
  );

  final int wireValue;
  final String label;
  final String wireName;
  final String keyName;
  final String compareKeyName;
  final String subtitle;
}

/// Timestamp scenario presets matching `TimestampPreset` in `date-text/example/src/state.rs`.
enum DateTextTimestampPreset {
  soonFuture('+2m 30s', 'preset-btn-soon'),
  longFuture('+2h 15m', 'preset-btn-long'),
  recentPast('-45m', 'preset-btn-past'),
  elapsedStopwatch('Stopwatch', 'preset-btn-stopwatch'),
  unsetFallback('Fallback', 'preset-btn-fallback');

  const DateTextTimestampPreset(this.label, this.keyName);

  final String label;
  final String keyName;
}

/// Reference UTC epoch presets matching `EpochPreset` in `date-text/example/src/state.rs`.
enum DateTextEpochPreset {
  leapDay2024('2024-02-29', epochLeapDay2024, 'epoch-btn-leap2024'),
  solstice2030('2030-06-21', epochSolstice2030, 'epoch-btn-solstice2030'),
  pre1970('1969-12-31', epochPre1970, 'epoch-btn-pre1970');

  const DateTextEpochPreset(this.label, this.epochS, this.keyName);

  final String label;
  final int epochS;
  final String keyName;
}

/// Resolved `nv.date_text` row parameters matching `DateTextSpec` in `date-text/example/src/state.rs`.
final class ResolvedDateTextRow {
  const ResolvedDateTextRow({
    required this.startEpochS,
    required this.targetEpochS,
    required this.mode,
    required this.fallback,
  });

  final int startEpochS;
  final int targetEpochS;
  final DateTextModeOption mode;
  final String fallback;

  int? get datetimeEpochS {
    if (targetEpochS != 0) {
      return targetEpochS;
    }
    if (startEpochS != 0) {
      return startEpochS;
    }
    return null;
  }

  String get iso8601Label {
    final epoch = datetimeEpochS;
    if (epoch == null) {
      return 'none';
    }
    return formatIso8601Utc(BigInt.from(epoch));
  }

  bool get isTimeVarying => switch (mode) {
        DateTextModeOption.timer ||
        DateTextModeOption.boundedCountdown =>
          targetEpochS != 0 || startEpochS != 0,
        DateTextModeOption.relative ||
        DateTextModeOption.offset =>
          targetEpochS != 0 || fallback.isEmpty,
        DateTextModeOption.time || DateTextModeOption.date => false,
      };

  String formatPreview(int nowEpochS) => formatDateText(
        startEpochS: BigInt.from(startEpochS),
        targetEpochS: BigInt.from(targetEpochS),
        mode: mode.wireValue,
        fallback: fallback,
        nowEpochS: BigInt.from(nowEpochS),
      );
}

/// Immutable configuration driving the Flutter `nv.date_text` showcase stage.
final class DateTextShowcaseConfig {
  const DateTextShowcaseConfig({
    this.mode = DateTextModeOption.boundedCountdown,
    this.preset = DateTextTimestampPreset.soonFuture,
    this.anchorEpochS = epochLeapDay2024,
    this.nudgeS = 0,
  });

  static const Size defaultStageSize = Size(680, 108);

  final DateTextModeOption mode;
  final DateTextTimestampPreset preset;
  final int anchorEpochS;
  final int nudgeS;

  DateTextEpochPreset? get selectedEpochPreset {
    for (final item in DateTextEpochPreset.values) {
      if (item.epochS == anchorEpochS) {
        return item;
      }
    }
    return null;
  }

  ResolvedDateTextRow resolveFor([DateTextModeOption? targetMode]) {
    final resolvedMode = targetMode ?? mode;
    return switch (preset) {
      DateTextTimestampPreset.soonFuture => ResolvedDateTextRow(
          startEpochS: anchorEpochS - 30,
          targetEpochS: anchorEpochS + 150 + nudgeS,
          mode: resolvedMode,
          fallback: '--',
        ),
      DateTextTimestampPreset.longFuture => ResolvedDateTextRow(
          startEpochS: anchorEpochS,
          targetEpochS: anchorEpochS + 8100 + nudgeS,
          mode: resolvedMode,
          fallback: '--',
        ),
      DateTextTimestampPreset.recentPast => ResolvedDateTextRow(
          startEpochS: anchorEpochS - 2700,
          targetEpochS: anchorEpochS - 2700 + nudgeS,
          mode: resolvedMode,
          fallback: '--',
        ),
      DateTextTimestampPreset.elapsedStopwatch => ResolvedDateTextRow(
          startEpochS: anchorEpochS - 3665 - nudgeS,
          targetEpochS: 0,
          mode: resolvedMode,
          fallback: 'Idle',
        ),
      DateTextTimestampPreset.unsetFallback => ResolvedDateTextRow(
          startEpochS: 0,
          targetEpochS: 0,
          mode: resolvedMode,
          fallback: '<no deadline>',
        ),
    };
  }

  ResolvedDateTextRow get primaryRow => resolveFor(mode);

  DateTextShowcaseConfig copyWith({
    DateTextModeOption? mode,
    DateTextTimestampPreset? preset,
    int? anchorEpochS,
    int? nudgeS,
  }) =>
      DateTextShowcaseConfig(
        mode: mode ?? this.mode,
        preset: preset ?? this.preset,
        anchorEpochS: anchorEpochS ?? this.anchorEpochS,
        nudgeS: nudgeS ?? this.nudgeS,
      );

  DateTextShowcaseConfig selectPreset(DateTextTimestampPreset next) =>
      copyWith(preset: next, nudgeS: 0);

  DateTextShowcaseConfig selectEpoch(DateTextEpochPreset next) =>
      copyWith(anchorEpochS: next.epochS, nudgeS: 0);

  DateTextShowcaseConfig withAnchorEpoch(int nextEpochS) =>
      copyWith(anchorEpochS: nextEpochS, nudgeS: 0);

  DateTextShowcaseConfig nudgedBy(int deltaS) => copyWith(nudgeS: nudgeS + deltaS);

  DateTextShowcaseConfig resetNudge() => copyWith(nudgeS: 0);

  @override
  bool operator ==(Object other) =>
      other is DateTextShowcaseConfig &&
      other.mode == mode &&
      other.preset == preset &&
      other.anchorEpochS == anchorEpochS &&
      other.nudgeS == nudgeS;

  @override
  int get hashCode => Object.hash(mode, preset, anchorEpochS, nudgeS);
}
