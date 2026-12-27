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

bool _isUtcTz(String tz) {
  final s = tz.trim().toUpperCase();
  return s.isEmpty || s == 'UTC' || s == 'Z' || s == 'ETC/UTC' || s == 'GMT' || s == 'ETC/GMT';
}

int _resolveOffsetSeconds(String tz, BigInt epochS) {
  if (_isUtcTz(tz)) return 0;
  var s = tz.trim();
  final up = s.toUpperCase();
  if (up == 'LOCAL' || up == 'SYSTEM') {
    final ms = epochS * BigInt.from(1000);
    if (ms >= BigInt.from(-8640000000000000) && ms <= BigInt.from(8640000000000000)) {
      return DateTime.fromMillisecondsSinceEpoch(ms.toInt(), isUtc: true).toLocal().timeZoneOffset.inSeconds;
    }
    return DateTime.now().timeZoneOffset.inSeconds;
  }
  final builtin = _builtinIanaOffsetSeconds(s, epochS);
  if (builtin != null) return builtin;
  if (up.startsWith('UTC') || up.startsWith('GMT')) {
    s = s.substring(3);
  }
  if (s.length < 2 || (s[0] != '+' && s[0] != '-')) return 0;
  final sign = s[0] == '-' ? -1 : 1;
  final rest = s.substring(1);
  int? h;
  int? m;
  if (rest.contains(':')) {
    final parts = rest.split(':');
    if (parts.length == 2 && parts[1].length == 2) {
      h = int.tryParse(parts[0]);
      m = int.tryParse(parts[1]);
    }
  } else if (rest.length == 4) {
    h = int.tryParse(rest.substring(0, 2));
    m = int.tryParse(rest.substring(2));
  } else if (rest.length <= 2) {
    h = int.tryParse(rest);
    m = 0;
  }
  if (h == null || m == null || h < 0 || h > 18 || m < 0 || m >= 60) return 0;
  final total = sign * (h * 3600 + m * 60);
  return total.abs() <= 18 * 3600 ? total : 0;
}

String _formatIsoOffset(int offS) {
  final sign = offS < 0 ? '-' : '+';
  final mag = offS.abs();
  return '$sign${_pad2(mag ~/ 3600)}:${_pad2((mag % 3600) ~/ 60)}';
}

const List<String> _enMonths = <String>[
  'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec',
];
const List<String> _deMonths = <String>[
  'Jan.', 'Feb.', 'März', 'Apr.', 'Mai', 'Juni', 'Juli', 'Aug.', 'Sept.', 'Okt.', 'Nov.', 'Dez.',
];

String _primaryLang(String locale) {
  final t = locale.trim();
  if (t.isEmpty) return 'en';
  final cut = t.indexOf(RegExp(r'[-_]'));
  final head = cut < 0 ? t : t.substring(0, cut);
  return head.isEmpty ? 'en' : head.toLowerCase();
}

const _frMonths = <String>[
  'janv.', 'févr.', 'mars', 'avr.', 'mai', 'juin',
  'juil.', 'août', 'sept.', 'oct.', 'nov.', 'déc.',
];
const _esMonths = <String>[
  'ene', 'feb', 'mar', 'abr', 'may', 'jun',
  'jul', 'ago', 'sept', 'oct', 'nov', 'dic',
];
const _arMonths = <String>[
  'يناير', 'فبراير', 'مارس', 'أبريل', 'مايو', 'يونيو',
  'يوليو', 'أغسطس', 'سبتمبر', 'أكتوبر', 'نوفمبر', 'ديسمبر',
];
const _heMonths = <String>[
  'ינו׳', 'פבר׳', 'מרץ', 'אפר׳', 'מאי', 'יוני',
  'יולי', 'אוג׳', 'ספט׳', 'אוק׳', 'נוב׳', 'דצמ׳',
];

String _formatCalDate(String lang, BigInt year, int month, int day, bool includeYear) {
  final mi = (month - 1).clamp(0, 11);
  if (lang == 'ja' || lang == 'zh') return includeYear ? '$year年$month月$day日' : '$month月$day日';
  if (lang == 'ko') return includeYear ? '$year년 $month월 $day일' : '$month월 $day일';
  if (lang == 'de') return includeYear ? '$day. ${_deMonths[mi]} $year' : '$day. ${_deMonths[mi]}';
  if (lang == 'fr') return includeYear ? '$day ${_frMonths[mi]} $year' : '$day ${_frMonths[mi]}';
  if (lang == 'es') return includeYear ? '$day ${_esMonths[mi]} $year' : '$day ${_esMonths[mi]}';
  if (lang == 'ar') return includeYear ? '$day ${_arMonths[mi]} $year' : '$day ${_arMonths[mi]}';
  if (lang == 'he' || lang == 'iw') return includeYear ? '$day ב${_heMonths[mi]} $year' : '$day ב${_heMonths[mi]}';
  final m = _enMonths[mi];
  return includeYear ? '$m $day, ${_formatYear(year)}' : '$m $day';
}

String _formatNaturalRelative(BigInt targetEpochS, BigInt nowEpochS, String timeZone, String locale) {
  final diff = targetEpochS - nowEpochS;
  final absS = diff.abs();
  final future = diff > BigInt.zero;
  final lang = _primaryLang(locale);
  if (absS < _secPerMin) {
    return switch (lang) {
      'de' => 'gerade eben',
      'fr' => 'à l’instant',
      'es' => 'ahora mismo',
      'ja' => 'たった今',
      'zh' => '刚刚',
      'ko' => '방금',
      'ar' => 'الآن',
      'he' || 'iw' => 'ממש עכשיו',
      _ => 'just now',
    };
  }
  String fmtUnit(BigInt count, bool isHour) {
    if (lang == 'de') return '${future ? 'in' : 'vor'} $count ${isHour ? 'Std.' : 'Min.'}';
    if (lang == 'fr') return '${future ? 'dans' : 'il y a'} $count ${isHour ? 'h' : 'min'}';
    if (lang == 'es') return '${future ? 'en' : 'hace'} $count ${isHour ? 'h' : 'min'}';
    if (lang == 'ja') return '$count${isHour ? '時間' : '分'}${future ? '後' : '前'}';
    if (lang == 'zh') return '$count${isHour ? '小时' : '分钟'}${future ? '后' : '前'}';
    if (lang == 'ko') return '$count${isHour ? '시간' : '분'} ${future ? '후' : '전'}';
    if (lang == 'ar') {
      final p = future ? 'خلال ' : 'منذ ';
      final n100 = (count % BigInt.from(100)).toInt();
      if (count == BigInt.one) return '$p${isHour ? 'ساعة' : 'دقيقة'}';
      if (count == BigInt.two) return '$p${isHour ? 'ساعتين' : 'دقيقتين'}';
      if (n100 >= 3 && n100 <= 10) return '$p$count ${isHour ? 'ساعات' : 'دقائق'}';
      return '$p$count ${isHour ? 'ساعة' : 'دقيقة'}';
    }
    if (lang == 'he' || lang == 'iw') {
      final p = future ? 'בעוד ' : 'לפני ';
      if (count == BigInt.one) return '$p${isHour ? 'שעה' : 'דקה'}';
      if (isHour && count == BigInt.two) return '${p}שעתיים';
      return '$p$count ${isHour ? 'שע׳' : 'דק׳'}';
    }
    final u = isHour ? 'h' : 'm';
    return future ? 'in $count$u' : '$count$u ago';
  }
  if (absS < _secPerHour) return fmtUnit(absS ~/ _secPerMin, false);
  final tLocal = targetEpochS + BigInt.from(_resolveOffsetSeconds(timeZone, targetEpochS));
  final nLocal = nowEpochS + BigInt.from(_resolveOffsetSeconds(timeZone, nowEpochS));
  final dayDiff = _divEuclid(tLocal, _secPerDay) - _divEuclid(nLocal, _secPerDay);
  if (dayDiff == BigInt.zero) return fmtUnit(absS ~/ _secPerHour, true);
  if (dayDiff == BigInt.from(-1)) {
    return switch (lang) {
      'de' => 'gestern', 'fr' => 'hier', 'es' => 'ayer', 'ja' => '昨日',
      'zh' => '昨天', 'ko' => '어제', 'ar' => 'أمس', 'he' || 'iw' => 'אתמול', _ => 'yesterday',
    };
  }
  if (dayDiff == BigInt.one) {
    return switch (lang) {
      'de' => 'morgen', 'fr' => 'demain', 'es' => 'mañana', 'ja' => '明日',
      'zh' => '明天', 'ko' => '내일', 'ar' => 'غدًا', 'he' || 'iw' => 'מחר', _ => 'tomorrow',
    };
  }
  final tc = utcComponents(tLocal);
  final nc = utcComponents(nLocal);
  return _formatCalDate(lang, tc.year, tc.month, tc.day, tc.year != nc.year);
}

/// Formats a localized exact local + UTC hover tooltip for [epochS] in [timeZone].
String formatDateTextTooltip(BigInt epochS, {String timeZone = '', String locale = ''}) {
  final lang = _primaryLang(locale);
  final u = utcComponents(epochS);
  final utcIso =
      '${_formatYear(u.year)}-${_pad2(u.month)}-${_pad2(u.day)} ${_pad2(u.hour)}:${_pad2(u.minute)}:${_pad2(u.second)} UTC';
  if (_isUtcTz(timeZone)) {
    return '${_formatCalDate(lang, u.year, u.month, u.day, true)}, ${_pad2(u.hour)}:${_pad2(u.minute)}:${_pad2(u.second)} UTC';
  }
  final offS = _resolveOffsetSeconds(timeZone, epochS);
  final l = utcComponents(epochS + BigInt.from(offS));
  return '${_formatCalDate(lang, l.year, l.month, l.day, true)}, '
      '${_pad2(l.hour)}:${_pad2(l.minute)}:${_pad2(l.second)} ${_formatIsoOffset(offS)} ($utcIso)';
}

BigInt _unixDaysFromYmd(BigInt year, int month, int day) {
  final y = year - (month <= 2 ? BigInt.one : BigInt.zero);
  final era = _divEuclid(y, BigInt.from(400));
  final yoe = y - era * BigInt.from(400);
  final doy = BigInt.from((153 * (month > 2 ? month - 3 : month + 9) + 2) ~/ 5 + day - 1);
  final doe = yoe * BigInt.from(365) + yoe ~/ BigInt.from(4) - yoe ~/ BigInt.from(100) + doy;
  return era * _daysPerEra + doe - _daysOffset;
}

int _nthDowDay(BigInt year, int month, int week, int dow) {
  final leap = (year % BigInt.from(4) == BigInt.zero && year % BigInt.from(100) != BigInt.zero) ||
      (year % BigInt.from(400) == BigInt.zero);
  final dim = month == 2
      ? (leap ? 29 : 28)
      : (month == 4 || month == 6 || month == 9 || month == 11 ? 30 : 31);
  final firstDays = _unixDaysFromYmd(year, month, 1);
  final firstDow = _remEuclid(firstDays + BigInt.from(4), BigInt.from(7)).toInt();
  final off = (dow + 7 - firstDow) % 7;
  if (week >= 5) {
    var d = 1 + off;
    while (d + 7 <= dim) d += 7;
    return d;
  }
  return 1 + off + (week > 0 ? week - 1 : 0) * 7;
}

bool _evalDstRule(int kind, int stdOff, int dstOff, BigInt epochS) {
  // (sm, sw, sd, sSec, em, ew, ed, eSec, utcAnchored)
  const rules = <(int, int, int, int, int, int, int, int, bool)>[
    (3, 5, 0, 3600, 10, 5, 0, 3600, true),     // 1: EU (last Sun Mar/Oct 01:00 UTC)
    (3, 2, 0, 7200, 11, 1, 0, 7200, false),    // 2: US (2nd Sun Mar / 1st Sun Nov 02:00 local)
    (10, 1, 0, 7200, 4, 1, 0, 10800, false),   // 3: AU mainland (1st Sun Oct 02:00 / Apr 03:00)
    (10, 1, 0, 7200, 4, 1, 0, 7200, false),    // 4: AU Lord Howe (1st Sun Oct 02:00 / Apr 02:00)
    (9, 5, 0, 7200, 4, 1, 0, 10800, false),    // 5: NZ (last Sun Sep 02:00 / 1st Sun Apr 03:00)
  ];
  if (kind < 1 || kind > rules.length) return false;
  final r = rules[kind - 1];
  final yr = utcComponents(epochS).year;
  final sDay = _nthDowDay(yr, r.$1, r.$2, r.$3);
  final eDay = _nthDowDay(yr, r.$5, r.$6, r.$7);
  final sBase = _unixDaysFromYmd(yr, r.$1, sDay) * _secPerDay + BigInt.from(r.$4);
  final eBase = _unixDaysFromYmd(yr, r.$5, eDay) * _secPerDay + BigInt.from(r.$8);
  final sUtc = r.$9 ? sBase : sBase - BigInt.from(stdOff);
  final eUtc = r.$9 ? eBase : eBase - BigInt.from(dstOff);
  return sUtc < eUtc ? (epochS >= sUtc && epochS < eUtc) : (epochS >= sUtc || epochS < eUtc);
}

int? _builtinIanaOffsetSeconds(String id, BigInt epochS) {
  const zones = <String, (int, int, int)>{
    'Europe/London': (0, 3600, 1), 'Europe/Berlin': (3600, 7200, 1), 'Europe/Paris': (3600, 7200, 1),
    'Europe/Zurich': (3600, 7200, 1), 'Europe/Amsterdam': (3600, 7200, 1), 'Europe/Madrid': (3600, 7200, 1),
    'Europe/Rome': (3600, 7200, 1), 'Europe/Stockholm': (3600, 7200, 1), 'Europe/Warsaw': (3600, 7200, 1),
    'Europe/Athens': (7200, 10800, 1), 'Europe/Helsinki': (7200, 10800, 1), 'Europe/Istanbul': (10800, 10800, 0),
    'America/St_Johns': (-12600, -9000, 2), 'America/New_York': (-18000, -14400, 2),
    'America/Toronto': (-18000, -14400, 2), 'America/Chicago': (-21600, -18000, 2),
    'America/Denver': (-25200, -21600, 2), 'America/Los_Angeles': (-28800, -25200, 2),
    'America/Vancouver': (-28800, -25200, 2), 'America/Phoenix': (-25200, -25200, 0),
    'America/Sao_Paulo': (-10800, -10800, 0), 'Asia/Dubai': (14400, 14400, 0),
    'Asia/Kolkata': (19800, 19800, 0), 'Asia/Kathmandu': (20700, 20700, 0),
    'Asia/Singapore': (28800, 28800, 0), 'Asia/Shanghai': (28800, 28800, 0),
    'Asia/Hong_Kong': (28800, 28800, 0), 'Asia/Tokyo': (32400, 32400, 0), 'Asia/Seoul': (32400, 32400, 0),
    'Australia/Sydney': (36000, 39600, 3), 'Australia/Melbourne': (36000, 39600, 3),
    'Australia/Adelaide': (34200, 37800, 3), 'Australia/Lord_Howe': (37800, 39600, 4),
    'Pacific/Auckland': (43200, 46800, 5),
  };
  final z = zones[id];
  if (z == null) return null;
  if (z.$3 == 0) return z.$1;
  return _evalDstRule(z.$3, z.$1, z.$2, epochS) ? z.$2 : z.$1;
}

BigInt _localMidnightEpochS(BigInt localDay, String timeZone) {
  final wallUtc = localDay * _secPerDay;
  final off1 = _resolveOffsetSeconds(timeZone, wallUtc);
  final cand1 = wallUtc - BigInt.from(off1);
  final off2 = _resolveOffsetSeconds(timeZone, cand1);
  if (off1 == off2) return cand1;
  final cand2 = wallUtc - BigInt.from(off2);
  final d2 = _divEuclid(cand2 + BigInt.from(_resolveOffsetSeconds(timeZone, cand2)), _secPerDay);
  if (d2 == localDay) return cand2;
  final d1 = _divEuclid(cand1 + BigInt.from(off2), _secPerDay);
  return d1 == localDay ? cand1 : cand2;
}

/// Exact adaptive delay in milliseconds until next visible boundary (`null` when static/past year).
int? nextDateTextChangeMs({
  required BigInt startEpochS,
  required BigInt targetEpochS,
  required int mode,
  int relativeStyle = NvRelativeTimestampStyle.compact,
  String timeZone = '',
  String fallback = '',
  required BigInt nowEpochS,
}) {
  if (!isDateTextTimeVarying(startEpochS: startEpochS, targetEpochS: targetEpochS, mode: mode, fallback: fallback)) {
    return null;
  }
  if (mode == NvDateTextMode.boundedCountdown && nowEpochS >= targetEpochS) return null;
  if (mode == NvDateTextMode.relative && relativeStyle == NvRelativeTimestampStyle.natural) {
    final absS = (targetEpochS - nowEpochS).abs();
    if (absS < _secPerMin) {
      final secs = (targetEpochS >= nowEpochS ? (absS + _secPerMin) : (_secPerMin - absS)).toInt();
      return (secs < 1 ? 1 : secs) * 1000;
    }
    if (absS < _secPerHour) {
      final rem = absS.remainder(_secPerMin).toInt();
      return (targetEpochS > nowEpochS ? (rem + 1) : (60 - rem)) * 1000;
    }
    final tLocal = targetEpochS + BigInt.from(_resolveOffsetSeconds(timeZone, targetEpochS));
    final nLocal = nowEpochS + BigInt.from(_resolveOffsetSeconds(timeZone, nowEpochS));
    final tDay = _divEuclid(tLocal, _secPerDay);
    final nDay = _divEuclid(nLocal, _secPerDay);
    final dayDiff = tDay - nDay;
    final nextMid = _localMidnightEpochS(nDay + BigInt.one, timeZone);
    final toMidDiff = nextMid - nowEpochS;
    final toMidnightS = toMidDiff > BigInt.zero ? toMidDiff.toInt() : 1;
    if (dayDiff == BigInt.zero) {
      final rem = absS.remainder(_secPerHour).toInt();
      final hourStepS = targetEpochS > nowEpochS ? (rem + 1) : (3600 - rem);
      return (hourStepS < toMidnightS ? hourStepS : toMidnightS) * 1000;
    }
    if (dayDiff == BigInt.from(-1)) return toMidnightS * 1000;
    if (dayDiff == BigInt.one) {
      final intoMinsS = (absS - BigInt.from(3599)).toInt();
      final clamped = intoMinsS < 1 ? 1 : intoMinsS;
      return (clamped < toMidnightS ? clamped : toMidnightS) * 1000;
    }
    final tc = utcComponents(tLocal);
    final nc = utcComponents(nLocal);
    if (dayDiff < BigInt.from(-1) && tc.year != nc.year) return null;
    final nyEp = _localMidnightEpochS(_unixDaysFromYmd(nc.year + BigInt.one, 1, 1), timeZone);
    final toNy = nyEp > nowEpochS ? (nyEp - nowEpochS).toInt() : 1;
    if (dayDiff < BigInt.from(-1)) return toNy * 1000;
    final tomEp = _localMidnightEpochS(tDay - BigInt.one, timeZone);
    final toTom = tomEp > nowEpochS ? (tomEp - nowEpochS).toInt() : 1;
    final best = (tc.year != nc.year && toNy < toTom) ? toNy : toTom;
    return best * 1000;
  }
  return 1000;
}

/// Formats an `nv.date_text` row deterministically at [nowEpochS], matching `DateText::format_into_with_options`.
String formatDateText({
  required BigInt startEpochS,
  required BigInt targetEpochS,
  required int mode,
  required String fallback,
  required BigInt nowEpochS,
  int relativeStyle = NvRelativeTimestampStyle.compact,
  String timeZone = '',
  String locale = '',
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
      if (relativeStyle == NvRelativeTimestampStyle.natural) {
        return _formatNaturalRelative(targetEpochS, nowEpochS, timeZone, locale);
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
      final c = utcComponents(targetEpochS + BigInt.from(_resolveOffsetSeconds(timeZone, targetEpochS)));
      return '${_pad2(c.hour)}:${_pad2(c.minute)}';

    case NvDateTextMode.date:
      if (targetEpochS == BigInt.zero && fallback.isNotEmpty) {
        return fallback;
      }
      final c = utcComponents(targetEpochS + BigInt.from(_resolveOffsetSeconds(timeZone, targetEpochS)));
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
