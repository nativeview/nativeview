/// Deterministic pure-Dart date/timer/ISO-8601 formatter matching `nativeview-date-text` Rust spec.
library;

import 'nv_date_text_tables.generated.dart';

final BigInt _secPerDay = BigInt.from(86400);
final BigInt _secPerHour = BigInt.from(3600);
final BigInt _secPerMin = BigInt.from(60);
final BigInt _daysOffset = BigInt.from(719468);
final BigInt _daysPerEra = BigInt.from(146097);

BigInt _divEuclid(BigInt a, BigInt b) {
  final q = a ~/ b;
  return a.remainder(b).isNegative ? q - BigInt.one : q;
}

BigInt _remEuclid(BigInt a, BigInt b) {
  final r = a.remainder(b);
  return r.isNegative ? r + b : r;
}

/// UTC calendar + clock components of Unix [epochS] using Howard Hinnant's civil-from-days algorithm.
({BigInt year, int month, int day, int hour, int minute, int second}) utcComponents(BigInt epochS) {
  final days = _divEuclid(epochS, _secPerDay);
  final secsOfDay = _remEuclid(epochS, _secPerDay).toInt();
  final hour = secsOfDay ~/ 3600;
  final minute = (secsOfDay % 3600) ~/ 60;
  final second = secsOfDay % 60;

  final z = days + _daysOffset;
  final era = _divEuclid(z, _daysPerEra);
  final doe = (z - era * _daysPerEra).toInt();
  final yoe = (doe - doe ~/ 1460 + doe ~/ 36524 - doe ~/ 146096) ~/ 365;
  final y = BigInt.from(yoe) + era * BigInt.from(400);
  final doy = doe - (365 * yoe + yoe ~/ 4 - yoe ~/ 100);
  final mp = (5 * doy + 2) ~/ 153;
  final day = doy - (153 * mp + 2) ~/ 5 + 1;
  final month = mp < 10 ? mp + 3 : mp - 9;
  final year = y + (month <= 2 ? BigInt.one : BigInt.zero);
  return (year: year, month: month, day: day, hour: hour, minute: minute, second: second);
}

String _pad2(int v) => v < 10 ? '0$v' : '$v';

String _formatYear(BigInt year) {
  if (year.isNegative) {
    return '-${year.abs().toString().padLeft(4, '0')}';
  }
  return year.toString().padLeft(4, '0');
}

/// Formats Unix [epochS] as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
String formatIso8601Utc(BigInt epochS) {
  final c = utcComponents(epochS);
  return '${_formatYear(c.year)}-${_pad2(c.month)}-${_pad2(c.day)}T'
      '${_pad2(c.hour)}:${_pad2(c.minute)}:${_pad2(c.second)}Z';
}

String _formatHms(BigInt totalSecs) {
  final hours = totalSecs ~/ _secPerHour;
  final mins = ((totalSecs.remainder(_secPerHour)) ~/ _secPerMin).toInt();
  final secs = (totalSecs.remainder(_secPerMin)).toInt();
  if (hours > BigInt.zero) {
    return '$hours:${_pad2(mins)}:${_pad2(secs)}';
  }
  return '$mins:${_pad2(secs)}';
}

String _formatCompactDuration(BigInt totalSecs) {
  if (totalSecs == BigInt.zero) {
    return '0s';
  }
  if (totalSecs < _secPerMin) {
    return '${totalSecs}s';
  }
  if (totalSecs < _secPerHour) {
    final mins = totalSecs ~/ _secPerMin;
    final secs = totalSecs.remainder(_secPerMin);
    return secs == BigInt.zero ? '${mins}m' : '${mins}m ${secs}s';
  }
  if (totalSecs < _secPerDay) {
    final hours = totalSecs ~/ _secPerHour;
    final mins = (totalSecs.remainder(_secPerHour)) ~/ _secPerMin;
    return mins == BigInt.zero ? '${hours}h' : '${hours}h ${mins}m';
  }
  final days = totalSecs ~/ _secPerDay;
  final hours = (totalSecs.remainder(_secPerDay)) ~/ _secPerHour;
  return hours == BigInt.zero ? '${days}d' : '${days}d ${hours}h';
}

/// Formats an `nv.date_text` row deterministically at [nowEpochS], matching `DateText::format_into`.
String formatDateText({
  required BigInt startEpochS,
  required BigInt targetEpochS,
  required int mode,
  required String fallback,
  required BigInt nowEpochS,
}) {
  switch (mode) {
    case NvDateTextMode.timer:
      if (targetEpochS != BigInt.zero) {
        return _formatHms((targetEpochS - nowEpochS).abs());
      }
      if (startEpochS != BigInt.zero) {
        final elapsed = nowEpochS - startEpochS;
        return _formatHms(elapsed.isNegative ? BigInt.zero : elapsed);
      }
      return fallback.isNotEmpty ? fallback : '0:00';

    case NvDateTextMode.boundedCountdown:
      if (targetEpochS == BigInt.zero && startEpochS == BigInt.zero) {
        return fallback.isNotEmpty ? fallback : '0:00';
      }
      final effectiveNow =
          (startEpochS != BigInt.zero && nowEpochS < startEpochS) ? startEpochS : nowEpochS;
      final remaining = targetEpochS - effectiveNow;
      return _formatHms(remaining.isNegative ? BigInt.zero : remaining);

    case NvDateTextMode.relative:
      if (targetEpochS == BigInt.zero && fallback.isNotEmpty) {
        return fallback;
      }
      return _formatCompactDuration((targetEpochS - nowEpochS).abs());

    case NvDateTextMode.offset:
      if (targetEpochS == BigInt.zero && fallback.isNotEmpty) {
        return fallback;
      }
      final diff = targetEpochS - nowEpochS;
      if (diff == BigInt.zero) {
        return 'now';
      }
      return '${diff > BigInt.zero ? '+' : '-'}${_formatCompactDuration(diff.abs())}';

    case NvDateTextMode.time:
      if (targetEpochS == BigInt.zero && fallback.isNotEmpty) {
        return fallback;
      }
      final c = utcComponents(targetEpochS);
      return '${_pad2(c.hour)}:${_pad2(c.minute)}';

    case NvDateTextMode.date:
      if (targetEpochS == BigInt.zero && fallback.isNotEmpty) {
        return fallback;
      }
      final c = utcComponents(targetEpochS);
      return '${_formatYear(c.year)}-${_pad2(c.month)}-${_pad2(c.day)}';

    default:
      return fallback.isNotEmpty ? fallback : '0:00';
  }
}

/// Whether formatting depends on the live wall clock (`DateTextRef::is_time_varying`).
bool isDateTextTimeVarying({
  required BigInt startEpochS,
  required BigInt targetEpochS,
  required int mode,
  String fallback = '',
}) {
  switch (mode) {
    case NvDateTextMode.timer:
    case NvDateTextMode.boundedCountdown:
      return targetEpochS != BigInt.zero || startEpochS != BigInt.zero;
    case NvDateTextMode.relative:
    case NvDateTextMode.offset:
      return targetEpochS != BigInt.zero || fallback.isEmpty;
    case NvDateTextMode.time:
    case NvDateTextMode.date:
    default:
      return false;
  }
}
