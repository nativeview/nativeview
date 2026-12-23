import { NvDateTextMode } from '../ts/nv_date_text_tables.generated.ts';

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
  fallback?: string;
  nowEpochS?: number | bigint;
}

/** Deterministic formatter matching `nativeview_date_text::DateText::format_into`. */
export function formatDateText(options: FormatDateTextOptions): string {
  const start = toEpochSecondsBigInt(options.startEpochS);
  const target = toEpochSecondsBigInt(options.targetEpochS);
  const mode = parseDateTextModeInput(options.mode);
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
      const c = utcComponents(target);
      return `${pad2(c.hour)}:${pad2(c.minute)}`;
    }
    case NvDateTextMode.DATE: {
      if (target === 0n && fallback.length > 0) return fallback;
      const c = utcComponents(target);
      return `${formatYear(c.year)}-${pad2(c.month)}-${pad2(c.day)}`;
    }
    default:
      return fallback.length > 0 ? fallback : '0:00';
  }
}
