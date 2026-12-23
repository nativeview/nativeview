import { NvDateTextMode } from '../ts/nv_date_text_tables.generated.ts';
import {
  dateTextModeToken,
  epochMsToSeconds,
  formatDateText,
  formatIso8601Utc,
  isDateTextTimeVarying,
  parseDateTextModeInput,
  toEpochSecondsBigInt,
  type DateTextModeInput,
} from './format.ts';

function parseBigIntAttr(value: string | null): bigint {
  if (value === null || value.trim() === '') return 0n;
  try {
    return BigInt(value.trim());
  } catch {
    const n = Number(value);
    return Number.isFinite(n) ? BigInt(Math.trunc(n)) : 0n;
  }
}

function parseOptionalBigIntAttr(value: string | null): bigint | null {
  if (value === null || value.trim() === '') return null;
  try {
    return BigInt(value.trim());
  } catch {
    const n = Number(value);
    return Number.isFinite(n) ? BigInt(Math.trunc(n)) : null;
  }
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-date-text>` rendering semantic `<time datetime="...">`
 * with deterministic countdown, timer, relative, offset, UTC date, and UTC time formatting
 * and zero NativeView scene or WASM dependency.
 */
export class NvDateTextElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'start-epoch-s',
    'target-epoch-s',
    'start-epoch-ms',
    'target-epoch-ms',
    'mode',
    'fallback',
    'now-epoch-s',
  ];

  private _startEpochS = 0n;
  private _targetEpochS = 0n;
  private _mode: number = NvDateTextMode.TIMER;
  private _fallback = '';
  private _fixedNowEpochS: bigint | null = null;
  private _connected = false;
  private _timeEl: HTMLElement | null = null;
  private _timerId: ReturnType<typeof setInterval> | null = null;

  get startEpochS(): bigint {
    return this._startEpochS;
  }
  set startEpochS(v: number | bigint) {
    this._startEpochS = toEpochSecondsBigInt(v);
    this.syncTimerAndRender();
  }

  get targetEpochS(): bigint {
    return this._targetEpochS;
  }
  set targetEpochS(v: number | bigint) {
    this._targetEpochS = toEpochSecondsBigInt(v);
    this.syncTimerAndRender();
  }

  set startEpochMs(v: number | bigint) {
    this._startEpochS = epochMsToSeconds(v);
    this.syncTimerAndRender();
  }

  set targetEpochMs(v: number | bigint) {
    this._targetEpochS = epochMsToSeconds(v);
    this.syncTimerAndRender();
  }

  get mode(): number {
    return this._mode;
  }
  set mode(v: DateTextModeInput) {
    this._mode = parseDateTextModeInput(v);
    this.syncTimerAndRender();
  }

  get fallback(): string {
    return this._fallback;
  }
  set fallback(v: string) {
    this._fallback = v ?? '';
    this.syncTimerAndRender();
  }

  get nowEpochS(): bigint | null {
    return this._fixedNowEpochS;
  }
  set nowEpochS(v: number | bigint | null) {
    this._fixedNowEpochS = v === null ? null : toEpochSecondsBigInt(v);
    this.syncTimerAndRender();
  }

  /** Formatted display text evaluated at `nowEpochS` (or the current wall clock). */
  get formattedText(): string {
    return formatDateText({
      startEpochS: this._startEpochS,
      targetEpochS: this._targetEpochS,
      mode: this._mode,
      fallback: this._fallback,
      nowEpochS: this._fixedNowEpochS ?? undefined,
    });
  }

  connectedCallback(): void {
    this._connected = true;
    if (this.style && !this.style.display) {
      this.style.display = 'inline';
    }
    this.syncTimerAndRender();
  }

  disconnectedCallback(): void {
    this._connected = false;
    this.stopTimer();
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'start-epoch-s':
        this._startEpochS = parseBigIntAttr(newValue);
        break;
      case 'target-epoch-s':
        this._targetEpochS = parseBigIntAttr(newValue);
        break;
      case 'start-epoch-ms':
        this._startEpochS = epochMsToSeconds(parseBigIntAttr(newValue));
        break;
      case 'target-epoch-ms':
        this._targetEpochS = epochMsToSeconds(parseBigIntAttr(newValue));
        break;
      case 'mode':
        this._mode = parseDateTextModeInput(newValue as DateTextModeInput | null);
        break;
      case 'fallback':
        this._fallback = newValue ?? '';
        break;
      case 'now-epoch-s':
        this._fixedNowEpochS = parseOptionalBigIntAttr(newValue);
        break;
      default:
        return;
    }
    this.syncTimerAndRender();
  }

  render(): void {
    if (!this._connected || typeof document === 'undefined') return;
    if (!this._timeEl) {
      const time = document.createElement('time');
      if (time.style) {
        time.style.fontVariantNumeric = 'tabular-nums';
      }
      this.appendChild(time);
      this._timeEl = time;
    }
    const token = dateTextModeToken(this._mode);
    const anchor = this._targetEpochS !== 0n ? this._targetEpochS : this._startEpochS;
    this.setAttribute('data-nv-date-mode', token);
    this._timeEl.setAttribute('data-nv-date-mode', token);
    if (anchor !== 0n) {
      this._timeEl.setAttribute('datetime', formatIso8601Utc(anchor));
    } else {
      this._timeEl.removeAttribute('datetime');
    }
    this._timeEl.textContent = this.formattedText;
  }

  private syncTimerAndRender(): void {
    this.render();
    const shouldTick =
      this._connected &&
      this._fixedNowEpochS === null &&
      isDateTextTimeVarying({
        startEpochS: this._startEpochS,
        targetEpochS: this._targetEpochS,
        mode: this._mode,
        fallback: this._fallback,
      });
    if (shouldTick) {
      if (this._timerId === null) {
        this._timerId = setInterval(() => this.render(), 1000);
      }
    } else {
      this.stopTimer();
    }
  }

  private stopTimer(): void {
    if (this._timerId !== null) {
      clearInterval(this._timerId);
      this._timerId = null;
    }
  }
}

/**
 * Registers the `<nv-date-text>` Light-DOM Custom Element (idempotent).
 */
export function defineNvDateTextElement(tagName = 'nv-date-text'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvDateTextElement);
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'nv-date-text': NvDateTextElement;
  }
}
