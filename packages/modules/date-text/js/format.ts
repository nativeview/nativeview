import {
  NvDateTextMode,
  NvRelativeTimestampStyle,
} from '../ts/nv_date_text_tables.generated.ts';

export type RelativeTimestampStyleToken = 'compact' | 'natural';
export type RelativeTimestampStyleInput = number | RelativeTimestampStyleToken;

export function parseRelativeTimestampStyleInput(
  input: RelativeTimestampStyleInput | null | undefined,
): number {
  if (input === NvRelativeTimestampStyle.NATURAL) return NvRelativeTimestampStyle.NATURAL;
  if (typeof input === 'string' && input.trim().toLowerCase() === 'natural') {
    return NvRelativeTimestampStyle.NATURAL;
  }
  return NvRelativeTimestampStyle.COMPACT;
}

export function relativeTimestampStyleToken(style: number): RelativeTimestampStyleToken {
  return style === NvRelativeTimestampStyle.NATURAL ? 'natural' : 'compact';
}

export type DateTextModeToken =
  | 'timer'
  | 'bounded-countdown'
  | 'relative'
  | 'time'
  | 'date'
  | 'offset';

export type DateTextModeInput = number | DateTextModeToken;

export interface UtcComponents {
  readonly year: bigint;
  readonly month: number;
  readonly day: number;
  readonly hour: number;
  readonly minute: number;
  readonly second: number;
}

const SEC_PER_DAY = 86_400n;
const SEC_PER_HOUR = 3_600n;
const SEC_PER_MIN = 60n;
const DAYS_OFFSET = 719_468n;
const DAYS_PER_ERA = 146_097n;

function divEuclid(a: bigint, b: bigint): bigint {
  const q = a / b;
  return a % b < 0n ? q - 1n : q;
}

function remEuclid(a: bigint, b: bigint): bigint {
  const r = a % b;
  return r < 0n ? r + b : r;
}

function pad2(v: number): string {
  return v < 10 ? `0${v}` : String(v);
}

function formatYear(year: bigint): string {
  if (year < 0n) {
    return `-${(-year).toString().padStart(4, '0')}`;
  }
  return year.toString().padStart(4, '0');
}

function formatHms(totalSecs: bigint): string {
  const hours = totalSecs / SEC_PER_HOUR;
  const mins = Number((totalSecs % SEC_PER_HOUR) / SEC_PER_MIN);
  const secs = Number(totalSecs % SEC_PER_MIN);
  if (hours > 0n) {
    return `${hours}:${pad2(mins)}:${pad2(secs)}`;
  }
  return `${mins}:${pad2(secs)}`;
}

function formatCompactDuration(totalSecs: bigint): string {
  if (totalSecs === 0n) return '0s';
  if (totalSecs < SEC_PER_MIN) return `${totalSecs}s`;
  if (totalSecs < SEC_PER_HOUR) {
    const mins = totalSecs / SEC_PER_MIN;
    const secs = totalSecs % SEC_PER_MIN;
    return secs === 0n ? `${mins}m` : `${mins}m ${secs}s`;
  }
  if (totalSecs < SEC_PER_DAY) {
    const hours = totalSecs / SEC_PER_HOUR;
    const mins = (totalSecs % SEC_PER_HOUR) / SEC_PER_MIN;
    return mins === 0n ? `${hours}h` : `${hours}h ${mins}m`;
  }
  const days = totalSecs / SEC_PER_DAY;
  const hours = (totalSecs % SEC_PER_DAY) / SEC_PER_HOUR;
  return hours === 0n ? `${days}d` : `${days}d ${hours}h`;
}

/** Converts a number or bigint epoch second to bigint (non-finite numbers become `0n`). */
export function toEpochSecondsBigInt(value: number | bigint | null | undefined): bigint {
  if (typeof value === 'bigint') return value;
  if (typeof value === 'number' && Number.isFinite(value)) {
    return BigInt(Math.trunc(value));
  }
  return 0n;
}

/** Floor-converts Unix epoch milliseconds to Unix epoch seconds. */
export function epochMsToSeconds(epochMs: number | bigint): bigint {
  if (typeof epochMs === 'bigint') {
    return divEuclid(epochMs, 1_000n);
  }
  if (!Number.isFinite(epochMs)) return 0n;
  return BigInt(Math.floor(epochMs / 1000));
}

/** Parses either a wire `NvDateTextMode` discriminant or kebab-case mode token. */
export function parseDateTextModeInput(
  input: DateTextModeInput | null | undefined,
): number {
  if (typeof input === 'number') {
    switch (input) {
      case NvDateTextMode.BOUNDED_COUNTDOWN:
      case NvDateTextMode.RELATIVE:
      case NvDateTextMode.TIME:
      case NvDateTextMode.DATE:
      case NvDateTextMode.OFFSET:
      case NvDateTextMode.TIMER:
        return input;
      default:
        return NvDateTextMode.TIMER;
    }
  }
  if (typeof input === 'string') {
    switch (input.trim().toLowerCase()) {
      case 'bounded-countdown':
      case 'bounded_countdown':
      case 'countdown':
        return NvDateTextMode.BOUNDED_COUNTDOWN;
      case 'relative':
        return NvDateTextMode.RELATIVE;
      case 'time':
        return NvDateTextMode.TIME;
      case 'date':
        return NvDateTextMode.DATE;
      case 'offset':
        return NvDateTextMode.OFFSET;
      case 'timer':
      default:
        return NvDateTextMode.TIMER;
    }
  }
  return NvDateTextMode.TIMER;
}

/** Stable kebab-case mode token matching `nativeview_date_text::DateTextMode::as_str`. */
export function dateTextModeToken(mode: number): DateTextModeToken {
  switch (mode) {
    case NvDateTextMode.BOUNDED_COUNTDOWN:
      return 'bounded-countdown';
    case NvDateTextMode.RELATIVE:
      return 'relative';
    case NvDateTextMode.TIME:
      return 'time';
    case NvDateTextMode.DATE:
      return 'date';
    case NvDateTextMode.OFFSET:
      return 'offset';
    case NvDateTextMode.TIMER:
    default:
      return 'timer';
  }
}

/** Howard Hinnant's civil-from-days UTC algorithm matching `nativeview_date_text::utc_components`. */
export function utcComponents(epochS: number | bigint): UtcComponents {
  const sec = toEpochSecondsBigInt(epochS);
  const days = divEuclid(sec, SEC_PER_DAY);
  const secsOfDay = Number(remEuclid(sec, SEC_PER_DAY));
  const hour = Math.trunc(secsOfDay / 3600);
  const minute = Math.trunc((secsOfDay % 3600) / 60);
  const second = secsOfDay % 60;

  const z = days + DAYS_OFFSET;
  const era = divEuclid(z, DAYS_PER_ERA);
  const doe = Number(z - era * DAYS_PER_ERA);
  const yoe = Math.trunc((doe - Math.trunc(doe / 1460) + Math.trunc(doe / 36524) - Math.trunc(doe / 146096)) / 365);
  const y = BigInt(yoe) + era * 400n;
  const doy = doe - (365 * yoe + Math.trunc(yoe / 4) - Math.trunc(yoe / 100));
  const mp = Math.trunc((5 * doy + 2) / 153);
  const day = doy - Math.trunc((153 * mp + 2) / 5) + 1;
  const month = mp < 10 ? mp + 3 : mp - 9;
  const year = y + (month <= 2 ? 1n : 0n);
  return { year, month, day, hour, minute, second };
}

/** Formats Unix `epochS` as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`). */
export function formatIso8601Utc(epochS: number | bigint): string {
  const c = utcComponents(epochS);
  return `${formatYear(c.year)}-${pad2(c.month)}-${pad2(c.day)}T${pad2(c.hour)}:${pad2(c.minute)}:${pad2(c.second)}Z`;
}

/** Whether formatting depends on the live wall clock (`DateTextRef::is_time_varying`). */
export function isDateTextTimeVarying(options: {
  startEpochS?: number | bigint;
  targetEpochS?: number | bigint;
  mode?: DateTextModeInput;
  fallback?: string;
}): boolean {
  const start = toEpochSecondsBigInt(options.startEpochS);
  const target = toEpochSecondsBigInt(options.targetEpochS);
  const mode = parseDateTextModeInput(options.mode);
  const fallback = options.fallback ?? '';
  switch (mode) {
    case NvDateTextMode.TIMER:
    case NvDateTextMode.BOUNDED_COUNTDOWN:
      return target !== 0n || start !== 0n;
    case NvDateTextMode.RELATIVE:
    case NvDateTextMode.OFFSET:
      return target !== 0n || fallback.length === 0;
    case NvDateTextMode.TIME:
    case NvDateTextMode.DATE:
    default:
      return false;
  }
}

export interface FormatDateTextOptions {
  startEpochS?: number | bigint;
  targetEpochS?: number | bigint;
  mode?: DateTextModeInput;
  relativeStyle?: RelativeTimestampStyleInput;
  timeZone?: string;
  locale?: string;
  fallback?: string;
  nowEpochS?: number | bigint;
  /** Optional wall-clock milliseconds for sub-second boundary scheduling (`nextDateTextChangeMs`). */
  nowEpochMs?: number;
}

function isUtcTimeZone(tz: string): boolean {
  const s = tz.trim().toUpperCase();
  return s === '' || s === 'UTC' || s === 'Z' || s === 'ETC/UTC' || s === 'GMT' || s === 'ETC/GMT';
}

function parseFixedOffsetSeconds(tz: string): number | null {
  let s = tz.trim();
  const up = s.toUpperCase();
  if (up.startsWith('UTC') || up.startsWith('GMT')) s = s.slice(3);
  if (s.length < 2 || (s[0] !== '+' && s[0] !== '-')) return null;
  const sign = s[0] === '-' ? -1 : 1;
  const rest = s.slice(1);
  let h = 0;
  let m = 0;
  if (rest.includes(':')) {
    const parts = rest.split(':');
    if (parts.length !== 2 || parts[1].length !== 2 || !/^\d{1,2}$/.test(parts[0]) || !/^\d{2}$/.test(parts[1])) {
      return null;
    }
    h = Number(parts[0]);
    m = Number(parts[1]);
  } else if (/^\d{4}$/.test(rest)) {
    h = Number(rest.slice(0, 2));
    m = Number(rest.slice(2));
  } else if (/^\d{1,2}$/.test(rest)) {
    h = Number(rest);
  } else {
    return null;
  }
  if (h > 18 || m >= 60) return null;
  const total = sign * (h * 3600 + m * 60);
  return Math.abs(total) <= 18 * 3600 ? total : null;
}

const _zonedFmtCache = new Map<string, Intl.DateTimeFormat>();
const _calFmtCache = new Map<string, Intl.DateTimeFormat>();
const _rtfCache = new Map<string, Intl.RelativeTimeFormat>();

function getRelativeFormatter(locale: string): Intl.RelativeTimeFormat | null {
  if (typeof Intl === 'undefined' || typeof Intl.RelativeTimeFormat === 'undefined') return null;
  const key = locale || 'en';
  let fmt = _rtfCache.get(key);
  if (!fmt) {
    if (_rtfCache.size >= 32) _rtfCache.clear();
    try {
      fmt = new Intl.RelativeTimeFormat(key, { style: 'short', numeric: 'always' });
      _rtfCache.set(key, fmt);
    } catch {
      return null;
    }
  }
  return fmt;
}

function getZonedFormatter(tzOpt: string | undefined): Intl.DateTimeFormat {
  const key = tzOpt ?? '__local__';
  let fmt = _zonedFmtCache.get(key);
  if (!fmt) {
    if (_zonedFmtCache.size >= 64) _zonedFmtCache.clear();
    fmt = new Intl.DateTimeFormat('en-US', {
      timeZone: tzOpt,
      era: 'short',
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hourCycle: 'h23',
      timeZoneName: 'short',
    });
    _zonedFmtCache.set(key, fmt);
  }
  return fmt;
}

function formatCalendarDateIntl(epochS: bigint, timeZone: string, locale: string, includeYear: boolean): string {
  const loc = (locale || 'en-US').trim() || 'en-US';
  const tzTrim = timeZone.trim();
  const fixedOff = parseFixedOffsetSeconds(tzTrim);
  const tzOpt =
    fixedOff !== null || isUtcTimeZone(tzTrim)
      ? 'UTC'
      : tzTrim.toLowerCase() === 'local' || tzTrim.toLowerCase() === 'system'
        ? undefined
        : tzTrim;
  const effectiveEpochS = fixedOff !== null ? epochS + BigInt(fixedOff) : epochS;
  const ms = Number(effectiveEpochS) * 1000;
  if (Number.isFinite(ms) && Math.abs(ms) <= 8.64e15) {
    try {
      // Derive BCE from the resolved local year (`<= 0`) whenever the year is displayed so
      // `0001-01-01T00:00:00Z` in `Etc/GMT+2` (local `0000-12-31`) preserves its BC era.
      const isBce = includeYear && zonedComponents(epochS, timeZone).c.year <= 0n;
      const key = `${loc}|${tzOpt ?? '__local__'}|${includeYear ? 1 : 0}|${isBce ? 1 : 0}`;
      let fmt = _calFmtCache.get(key);
      if (!fmt) {
        if (_calFmtCache.size >= 64) _calFmtCache.clear();
        fmt = new Intl.DateTimeFormat(loc, {
          timeZone: tzOpt,
          month: 'short',
          day: 'numeric',
          ...(includeYear ? { year: 'numeric' } : {}),
          ...(isBce ? { era: 'short' } : {}),
        });
        _calFmtCache.set(key, fmt);
      }
      return fmt.format(new Date(ms));
    } catch {
      // Fallback below.
    }
  }
  const { c } = zonedComponents(epochS, timeZone);
  const m = EN_MONTHS[Math.max(0, Math.min(11, c.month - 1))];
  return includeYear ? `${m} ${c.day}, ${formatYear(c.year)}` : `${m} ${c.day}`;
}

function zonedComponents(epochS: bigint, timeZone: string): { c: UtcComponents; tzLabel: string } {
  if (isUtcTimeZone(timeZone)) return { c: utcComponents(epochS), tzLabel: 'UTC' };
  const fixed = parseFixedOffsetSeconds(timeZone);
  if (fixed !== null) {
    const sign = fixed < 0 ? '-' : '+';
    const mag = Math.abs(fixed);
    return {
      c: utcComponents(epochS + BigInt(fixed)),
      tzLabel: `${sign}${pad2(Math.trunc(mag / 3600))}:${pad2(Math.trunc((mag % 3600) / 60))}`,
    };
  }
  const ms = Number(epochS) * 1000;
  if (Number.isFinite(ms) && Math.abs(ms) <= 8.64e15) {
    try {
      const tzOpt =
        timeZone.trim().toLowerCase() === 'local' || timeZone.trim().toLowerCase() === 'system'
          ? undefined
          : timeZone.trim();
      const parts = getZonedFormatter(tzOpt).formatToParts(new Date(ms));
      const get = (type: string): string => parts.find((p) => p.type === type)?.value ?? '0';
      const hour = Number(get('hour')) % 24;
      const rawYear = Number(get('year'));
      const year = BigInt(get('era').includes('B') ? 1 - rawYear : rawYear);
      return {
        c: {
          year,
          month: Number(get('month')),
          day: Number(get('day')),
          hour,
          minute: Number(get('minute')),
          second: Number(get('second')),
        },
        tzLabel: get('timeZoneName') || timeZone,
      };
    } catch {
      // Invalid IANA zone falls back to UTC cleanly.
    }
  }
  return { c: utcComponents(epochS), tzLabel: 'UTC' };
}

function localUnixDays(c: UtcComponents): bigint {
  const y = c.year - (c.month <= 2 ? 1n : 0n);
  const era = (y >= 0n ? y : y - 399n) / 400n;
  const yoe = y - era * 400n;
  const m = BigInt(c.month);
  const doy = (153n * (m > 2n ? m - 3n : m + 9n) + 2n) / 5n + BigInt(c.day) - 1n;
  const doe = yoe * 365n + yoe / 4n - yoe / 100n + doy;
  return era * 146_097n + doe - 719_468n;
}

const EN_MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const;

function formatNaturalRelative(target: bigint, now: bigint, timeZone: string, locale: string): string {
  const diff = target - now;
  const abs = diff >= 0n ? diff : -diff;
  const future = diff > 0n;
  const lang = (locale || 'en').trim().split(/[-_]/)[0].toLowerCase() || 'en';
  if (abs < SEC_PER_MIN) {
    const map: Record<string, string> = {
      de: 'gerade eben', fr: 'à l’instant', es: 'ahora mismo',
      ja: 'たった今', zh: '刚刚', ko: '방금', ar: 'الآن', he: 'ממש עכשיו',
    };
    return map[lang] ?? 'just now';
  }
  const fmtUnit = (count: bigint, isHour: boolean): string => {
    if (lang === 'de') return `${future ? 'in' : 'vor'} ${count} ${isHour ? 'Std.' : 'Min.'}`;
    if (lang === 'fr') return `${future ? 'dans' : 'il y a'} ${count} ${isHour ? 'h' : 'min'}`;
    if (lang === 'es') return `${future ? 'en' : 'hace'} ${count} ${isHour ? 'h' : 'min'}`;
    if (lang === 'ja') return `${count}${isHour ? '時間' : '分'}${future ? '後' : '前'}`;
    if (lang === 'zh') return `${count}${isHour ? '小时' : '分钟'}${future ? '后' : '前'}`;
    if (lang === 'ko') return `${count}${isHour ? '시간' : '분'} ${future ? '후' : '전'}`;
    if (lang === 'ar' || lang === 'he' || lang === 'iw') {
      const rtf = getRelativeFormatter(locale || lang);
      if (rtf) return rtf.format(future ? Number(count) : -Number(count), isHour ? 'hour' : 'minute');
    }
    const u = isHour ? 'h' : 'm';
    return future ? `in ${count}${u}` : `${count}${u} ago`;
  };
  if (abs < SEC_PER_HOUR) return fmtUnit(abs / SEC_PER_MIN, false);
  const tc = zonedComponents(target, timeZone).c;
  const nc = zonedComponents(now, timeZone).c;
  const dayDiff = localUnixDays(tc) - localUnixDays(nc);
  if (dayDiff === 0n) return fmtUnit(abs / SEC_PER_HOUR, true);
  if (dayDiff === -1n) {
    const map: Record<string, string> = {
      de: 'gestern', fr: 'hier', es: 'ayer', ja: '昨日', zh: '昨天', ko: '어제', ar: 'أمس', he: 'אתמול',
    };
    return map[lang] ?? 'yesterday';
  }
  if (dayDiff === 1n) {
    const map: Record<string, string> = {
      de: 'morgen', fr: 'demain', es: 'mañana', ja: '明日', zh: '明天', ko: '내일', ar: 'غدًا', he: 'מחר',
    };
    return map[lang] ?? 'tomorrow';
  }
  return formatCalendarDateIntl(target, timeZone, locale, tc.year !== nc.year);
}

/** Formats a localized exact local + UTC hover tooltip for `epochS` in `timeZone`. */
export function formatDateTextTooltip(epochS: number | bigint, timeZone = '', locale = ''): string {
  const sec = toEpochSecondsBigInt(epochS);
  const u = utcComponents(sec);
  const utcIso = `${formatYear(u.year)}-${pad2(u.month)}-${pad2(u.day)} ${pad2(u.hour)}:${pad2(u.minute)}:${pad2(u.second)} UTC`;
  if (isUtcTimeZone(timeZone)) {
    return `${formatCalendarDateIntl(sec, 'UTC', locale, true)}, ${pad2(u.hour)}:${pad2(u.minute)}:${pad2(u.second)} UTC`;
  }
  const { c: l, tzLabel } = zonedComponents(sec, timeZone);
  return `${formatCalendarDateIntl(sec, timeZone, locale, true)}, ${pad2(l.hour)}:${pad2(l.minute)}:${pad2(l.second)} ${tzLabel} (${utcIso})`;
}

function localMidnightEpochS(localDay: bigint, timeZone: string): bigint {
  // Exact zero-oscillation first instant of `localDay` in `timeZone`, including midnight-skipping
  // DST transitions (e.g. America/Santiago, America/Havana, Asia/Amman spring-forward at 00:00).
  const wallUtc = localDay * SEC_PER_DAY;
  const p1 = zonedComponents(wallUtc, timeZone).c;
  const off1 = (localUnixDays(p1) - localDay) * SEC_PER_DAY + BigInt(p1.hour * 3600 + p1.minute * 60 + p1.second);
  const cand1 = wallUtc - off1;
  const p2 = zonedComponents(cand1, timeZone).c;
  const d2 = localUnixDays(p2);
  const off2 = (d2 - localDay) * SEC_PER_DAY + BigInt(p2.hour * 3600 + p2.minute * 60 + p2.second);
  if (off2 === 0n) return cand1;
  const cand2 = cand1 - off2;
  const d3 = localUnixDays(zonedComponents(cand2, timeZone).c);
  if (d3 === localDay) return cand2;
  // Midnight itself was skipped by a spring-forward gap (`cand2` fell back to `localDay - 1`):
  // return the first existing instant of `localDay` (`cand1`).
  return d2 === localDay ? cand1 : cand2;
}

/** Exact DST-aware adaptive delay in ms until the next visible text change (`null` when static/past year). */
export function nextDateTextChangeMs(options: FormatDateTextOptions): number | null {
  if (!isDateTextTimeVarying(options)) return null;
  const start = toEpochSecondsBigInt(options.startEpochS);
  const target = toEpochSecondsBigInt(options.targetEpochS);
  const mode = parseDateTextModeInput(options.mode);
  const relStyle = parseRelativeTimestampStyleInput(options.relativeStyle);
  const timeZone = options.timeZone ?? '';
  let now: bigint;
  let subMs = 0;
  if (options.nowEpochMs !== undefined) {
    const ms = Math.trunc(options.nowEpochMs);
    now = BigInt(Math.floor(ms / 1000));
    subMs = ((ms % 1000) + 1000) % 1000;
  } else if (options.nowEpochS !== undefined) {
    now = toEpochSecondsBigInt(options.nowEpochS);
  } else {
    const ms = Date.now();
    now = BigInt(Math.floor(ms / 1000));
    subMs = ((ms % 1000) + 1000) % 1000;
  }
  const toDelayMs = (secs: number): number => Math.max(1, secs * 1000 - subMs);
  if (mode === NvDateTextMode.BOUNDED_COUNTDOWN) {
    if ((target === 0n && start === 0n) || now >= target || (start !== 0n && start >= target)) {
      return null;
    }
    if (start !== 0n && now < start) {
      const firstChangeS = start + 1n < target ? start + 1n : target;
      return toDelayMs(Math.max(1, Number(firstChangeS - now)));
    }
    return toDelayMs(1);
  }
  if (mode === NvDateTextMode.TIMER) {
    if (target === 0n && start !== 0n && now < start) {
      return toDelayMs(Math.max(1, Number(start - now + 1n)));
    }
    return toDelayMs(1);
  }
  if (mode === NvDateTextMode.RELATIVE && relStyle === NvRelativeTimestampStyle.NATURAL) {
    const diff = target - now;
    const abs = diff >= 0n ? diff : -diff;
    if (abs < SEC_PER_MIN) {
      const secs = Number(target >= now ? abs + SEC_PER_MIN : SEC_PER_MIN - abs);
      return toDelayMs(Math.max(1, secs));
    }
    if (abs < SEC_PER_HOUR) {
      const rem = Number(abs % SEC_PER_MIN);
      return toDelayMs(diff > 0n ? rem + 1 : 60 - rem);
    }
    const tc = zonedComponents(target, timeZone).c;
    const nc = zonedComponents(now, timeZone).c;
    const tDay = localUnixDays(tc);
    const nDay = localUnixDays(nc);
    const dayDiff = tDay - nDay;
    const nextMid = localMidnightEpochS(nDay + 1n, timeZone);
    const toMidnightS = Math.max(1, Number(nextMid - now));
    if (dayDiff === 0n) {
      const rem = Number(abs % SEC_PER_HOUR);
      const hourStepS = diff > 0n ? rem + 1 : 3600 - rem;
      return toDelayMs(Math.min(hourStepS, toMidnightS));
    }
    if (dayDiff === -1n) return toDelayMs(toMidnightS);
    if (dayDiff === 1n) {
      const intoMinsS = Math.max(1, Number(abs - 3599n));
      return toDelayMs(Math.min(toMidnightS, intoMinsS));
    }
    if (dayDiff < -1n && tc.year !== nc.year) return null;
    const nyDay = localUnixDays({ year: nc.year + 1n, month: 1, day: 1, hour: 0, minute: 0, second: 0 });
    const toNewYearS = Math.max(1, Number(localMidnightEpochS(nyDay, timeZone) - now));
    if (dayDiff < -1n) return toDelayMs(toNewYearS);
    const toTomorrowS = Math.max(1, Number(localMidnightEpochS(tDay - 1n, timeZone) - now));
    const best = tc.year !== nc.year && toNewYearS < toTomorrowS ? toNewYearS : toTomorrowS;
    return toDelayMs(best);
  }
  if (mode === NvDateTextMode.RELATIVE || mode === NvDateTextMode.OFFSET) {
    const diff = target - now;
    if (diff > 0n) {
      if (diff <= SEC_PER_HOUR) return toDelayMs(1);
      if (diff <= SEC_PER_DAY) return toDelayMs(Number(diff % SEC_PER_MIN) + 1);
      return toDelayMs(Number(diff % SEC_PER_HOUR) + 1);
    }
    const abs = -diff;
    if (abs < SEC_PER_HOUR) return toDelayMs(1);
    if (abs < SEC_PER_DAY) return toDelayMs(60 - Number(abs % SEC_PER_MIN));
    return toDelayMs(3600 - Number(abs % SEC_PER_HOUR));
  }
  return toDelayMs(1);
}

/** Deterministic formatter matching `nativeview_date_text::DateText::format_into_with_options`. */
export function formatDateText(options: FormatDateTextOptions): string {
  const start = toEpochSecondsBigInt(options.startEpochS);
  const target = toEpochSecondsBigInt(options.targetEpochS);
  const mode = parseDateTextModeInput(options.mode);
  const relStyle = parseRelativeTimestampStyleInput(options.relativeStyle);
  const timeZone = options.timeZone ?? '';
  const locale = options.locale ?? '';
  const fallback = options.fallback ?? '';
  const now =
    options.nowEpochS !== undefined
      ? toEpochSecondsBigInt(options.nowEpochS)
      : BigInt(Math.floor(Date.now() / 1000));

  switch (mode) {
    case NvDateTextMode.TIMER: {
      if (target !== 0n) {
        const diff = target >= now ? target - now : now - target;
        return formatHms(diff);
      }
      if (start !== 0n) {
        const elapsed = now > start ? now - start : 0n;
        return formatHms(elapsed);
      }
      return fallback.length > 0 ? fallback : '0:00';
    }
    case NvDateTextMode.BOUNDED_COUNTDOWN: {
      if (target === 0n && start === 0n) {
        return fallback.length > 0 ? fallback : '0:00';
      }
      const effectiveNow = start !== 0n && now < start ? start : now;
      const remaining = target > effectiveNow ? target - effectiveNow : 0n;
      return formatHms(remaining);
    }
    case NvDateTextMode.RELATIVE: {
      if (target === 0n && fallback.length > 0) return fallback;
      if (relStyle === NvRelativeTimestampStyle.NATURAL) {
        return formatNaturalRelative(target, now, timeZone, locale);
      }
      const diff = target >= now ? target - now : now - target;
      return formatCompactDuration(diff);
    }
    case NvDateTextMode.OFFSET: {
      if (target === 0n && fallback.length > 0) return fallback;
      if (target === now) return 'now';
      const prefix = target > now ? '+' : '-';
      const diff = target > now ? target - now : now - target;
      return `${prefix}${formatCompactDuration(diff)}`;
    }
    case NvDateTextMode.TIME: {
      if (target === 0n && fallback.length > 0) return fallback;
      const { c } = zonedComponents(target, timeZone);
      return `${pad2(c.hour)}:${pad2(c.minute)}`;
    }
    case NvDateTextMode.DATE: {
      if (target === 0n && fallback.length > 0) return fallback;
      const { c } = zonedComponents(target, timeZone);
      return `${formatYear(c.year)}-${pad2(c.month)}-${pad2(c.day)}`;
    }
    default:
      return fallback.length > 0 ? fallback : '0:00';
  }
}
