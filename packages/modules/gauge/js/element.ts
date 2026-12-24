import { NvGaugeStyle } from '../ts/nv_gauge_tables.generated.ts';
import {
  gaugeStyleToken,
  isCircularGaugeStyle,
  normalizeGaugeFraction,
  parseGaugeStyleInput,
  type GaugeStyleInput,
} from './math.ts';

const SVG_NS = 'http://www.w3.org/2000/svg';
const RING_RADIUS = 16;
const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

function parseNumAttr(value: string | null, fallback: number): number {
  if (value === null || value.trim() === '') return fallback;
  const n = Number(value);
  return Number.isFinite(n) ? n : fallback;
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-gauge>` rendering circular SVG rings and linear `<meter>` bars
 * with ARIA meter semantics and zero NativeView scene or WASM dependency.
 */
export class NvGaugeElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'value',
    'min',
    'max',
    'gauge-style',
    'label',
    'value-text',
    'tint',
  ];

  private _value = 0;
  private _min = 0;
  private _max = 1;
  private _gaugeStyle: number = NvGaugeStyle.CIRCULAR;
  private _label = '';
  private _valueText = '';
  private _tint: string | null = null;
  private _connected = false;

  private _mode: 'circular' | 'linear' | null = null;
  private _meterEl: HTMLMeterElement | null = null;
  private _ringWrapEl: HTMLDivElement | null = null;
  private _arcEl: SVGElement | null = null;
  private _textEl: HTMLSpanElement | null = null;

  get value(): number {
    return this._value;
  }
  set value(v: number) {
    this._value = Number(v);
    this.render();
  }

  get min(): number {
    return this._min;
  }
  set min(v: number) {
    this._min = Number(v);
    this.render();
  }

  get max(): number {
    return this._max;
  }
  set max(v: number) {
    this._max = Number(v);
    this.render();
  }

  get gaugeStyle(): number {
    return this._gaugeStyle;
  }
  set gaugeStyle(v: GaugeStyleInput) {
    this._gaugeStyle = parseGaugeStyleInput(v);
    this.render();
  }

  get label(): string {
    return this._label;
  }
  set label(v: string) {
    this._label = v ?? '';
    this.render();
  }

  get valueText(): string {
    return this._valueText;
  }
  set valueText(v: string) {
    this._valueText = v ?? '';
    this.render();
  }

  get tint(): string | null {
    return this._tint;
  }
  set tint(v: string | null) {
    this._tint = v && v.trim() !== '' ? v.trim() : null;
    this.render();
  }

  get normalizedFraction(): number {
    return normalizeGaugeFraction(this._value, this._min, this._max);
  }

  connectedCallback(): void {
    this._connected = true;
    if (this.style && !this.style.display) {
      this.style.display = 'inline-block';
    }
    this.render();
  }

  disconnectedCallback(): void {
    this._connected = false;
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'value':
        this._value = parseNumAttr(newValue, 0);
        break;
      case 'min':
        this._min = parseNumAttr(newValue, 0);
        break;
      case 'max':
        this._max = parseNumAttr(newValue, 1);
        break;
      case 'gauge-style':
        this._gaugeStyle = parseGaugeStyleInput(newValue as GaugeStyleInput | null);
        break;
      case 'label':
        this._label = newValue ?? '';
        break;
      case 'value-text':
        this._valueText = newValue ?? '';
        break;
      case 'tint':
        this._tint = newValue && newValue.trim() !== '' ? newValue.trim() : null;
        break;
      default:
        return;
    }
    this.render();
  }

  render(): void {
    if (!this._connected || typeof document === 'undefined') return;
    const circular = isCircularGaugeStyle(this._gaugeStyle);
    const frac = this.normalizedFraction;
    const token = gaugeStyleToken(this._gaugeStyle);

    this.setAttribute('data-nv-gauge-style', token);
    if (this._tint) {
      this.style?.setProperty?.('--nv-gauge-tint', this._tint);
    } else {
      this.style?.removeProperty?.('--nv-gauge-tint');
    }

    if (circular) {
      this.ensureCircularDom();
      const wrap = this._ringWrapEl!;
      wrap.setAttribute('role', 'meter');
      wrap.setAttribute('aria-valuemin', String(this._min));
      wrap.setAttribute('aria-valuemax', String(this._max));
      wrap.setAttribute('aria-valuenow', String(Number.isFinite(this._value) ? this._value : 0));
      if (this._label) {
        wrap.setAttribute('aria-label', this._label);
      } else {
        wrap.removeAttribute('aria-label');
      }
      if (this._valueText) {
        wrap.setAttribute('aria-valuetext', this._valueText);
      } else {
        wrap.removeAttribute('aria-valuetext');
      }
      if (this._arcEl) {
        const dashOffset = RING_CIRCUMFERENCE * (1 - frac);
        this._arcEl.setAttribute('stroke-dasharray', String(RING_CIRCUMFERENCE));
        this._arcEl.setAttribute('stroke-dashoffset', String(dashOffset));
        this._arcEl.setAttribute('stroke', this._tint ?? 'currentColor');
      }
      if (this._textEl) {
        this._textEl.textContent = this._valueText;
      }
    } else {
      this.ensureLinearDom();
      const meter = this._meterEl!;
      const safeMin = Number.isFinite(this._min) ? this._min : 0;
      const safeMax = Number.isFinite(this._max) && this._max > safeMin ? this._max : safeMin + 1;
      const clampedVal = safeMin + frac * (safeMax - safeMin);
      meter.setAttribute('min', String(safeMin));
      meter.setAttribute('max', String(safeMax));
      meter.setAttribute('value', String(clampedVal));
      if (this._label) {
        meter.setAttribute('aria-label', this._label);
      } else {
        meter.removeAttribute('aria-label');
      }
      if (this._valueText) {
        meter.setAttribute('aria-valuetext', this._valueText);
      } else {
        meter.removeAttribute('aria-valuetext');
      }
      if (meter.style) {
        meter.style.accentColor = this._tint ?? '';
      }
    }
  }

  private clearChildren(): void {
    while (this.firstChild) {
      this.removeChild(this.firstChild);
    }
    this._meterEl = null;
    this._ringWrapEl = null;
    this._arcEl = null;
    this._textEl = null;
  }

  private ensureCircularDom(): void {
    if (this._mode === 'circular' && this._ringWrapEl) return;
    this.clearChildren();
    this._mode = 'circular';

    const wrap = document.createElement('div');
    wrap.style.position = 'relative';
    wrap.style.width = '100%';
    wrap.style.height = '100%';
    wrap.style.display = 'inline-flex';
    wrap.style.alignItems = 'center';
    wrap.style.justifyContent = 'center';

    const svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', '0 0 40 40');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('width', '100%');
    svg.setAttribute('height', '100%');

    const track = document.createElementNS(SVG_NS, 'circle');
    track.setAttribute('cx', '20');
    track.setAttribute('cy', '20');
    track.setAttribute('r', String(RING_RADIUS));
    track.setAttribute('fill', 'none');
    track.setAttribute('stroke', 'currentColor');
    track.setAttribute('stroke-opacity', '0.2');
    track.setAttribute('stroke-width', '4.5');

    const arc = document.createElementNS(SVG_NS, 'circle');
    arc.setAttribute('cx', '20');
    arc.setAttribute('cy', '20');
    arc.setAttribute('r', String(RING_RADIUS));
    arc.setAttribute('fill', 'none');
    arc.setAttribute('stroke', 'currentColor');
    arc.setAttribute('stroke-width', '4.5');
    arc.setAttribute('stroke-linecap', 'round');
    arc.setAttribute('transform', 'rotate(-90 20 20)');

    svg.appendChild(track);
    svg.appendChild(arc);

    const text = document.createElement('span');
    text.style.position = 'absolute';
    text.style.fontWeight = '600';
    text.style.pointerEvents = 'none';

    wrap.appendChild(svg);
    wrap.appendChild(text);
    this.appendChild(wrap);

    this._ringWrapEl = wrap;
    this._arcEl = arc;
    this._textEl = text;
  }

  private ensureLinearDom(): void {
    if (this._mode === 'linear' && this._meterEl) return;
    this.clearChildren();
    this._mode = 'linear';

    const meter = document.createElement('meter');
    meter.style.width = '100%';
    meter.style.height = '100%';
    meter.style.display = 'block';
    this.appendChild(meter);
    this._meterEl = meter;
  }
}

/**
 * Registers the `<nv-gauge>` Light-DOM Custom Element (idempotent).
 */
export function defineNvGaugeElement(tagName = 'nv-gauge'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvGaugeElement);
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'nv-gauge': NvGaugeElement;
  }
}
