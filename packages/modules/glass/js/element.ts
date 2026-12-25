import { NvGlassPolicy } from '../ts/nv_glass_policy.generated.ts';
import { NvGlassVariant } from '../ts/nv_glass_tables.generated.ts';
import {
  computeGlassStyles,
  encodeGlassFlags,
  parseGlassVariant,
  sanitizeMergeSpacing,
  type GlassVariantInput,
} from './optics.ts';

function parseBoolAttr(value: string | null, defaultValue: boolean): boolean {
  if (value === null) return defaultValue;
  const lower = value.trim().toLowerCase();
  if (lower === 'false' || lower === '0' || lower === 'no') return false;
  return true;
}

function parseNumAttr(value: string | null, defaultValue: number): number {
  if (value === null || value.trim() === '') return defaultValue;
  const n = Number(value);
  return Number.isFinite(n) ? n : defaultValue;
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-glass>` rendering a Liquid Glass material container with CSS
 * `backdrop-filter`, `-webkit-backdrop-filter`, translucent tint wash, and dual opposing specular
 * rim highlights. Children remain in the Light DOM for zero-overhead layout and styling.
 */
export class NvGlassElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'variant',
    'tint',
    'blur-radius',
    'corner-radius',
    'continuous-corners',
    'refraction',
    'specular',
    'interactive',
    'merge-group',
    'merge-spacing',
    'opacity',
  ];

  private _variant: number = NvGlassVariant.REGULAR;
  private _tint: string | null = null;
  private _blurRadius: number | null = null;
  private _cornerRadius = 16;
  private _continuousCorners = true;
  private _refraction = -1;
  private _specular = -1;
  private _interactive = false;
  private _mergeGroup = 0;
  private _mergeSpacing: number = NvGlassPolicy.glassDefaultMergeSpacingPx;
  private _opacity = 1;

  get variant(): number {
    return this._variant;
  }
  set variant(value: GlassVariantInput) {
    const next = parseGlassVariant(value);
    if (this._variant === next) return;
    this._variant = next;
    this.syncStyle();
  }

  get tint(): string | null {
    return this._tint;
  }
  set tint(value: string | null) {
    if (this._tint === value) return;
    this._tint = value;
    this.syncStyle();
  }

  get blurRadius(): number | null {
    return this._blurRadius;
  }
  set blurRadius(value: number | null) {
    const next = value !== null && Number.isFinite(value) && value >= 0 ? value : null;
    if (this._blurRadius === next) return;
    this._blurRadius = next;
    this.syncStyle();
  }

  get cornerRadius(): number {
    return this._cornerRadius;
  }
  set cornerRadius(value: number) {
    const next = Number.isFinite(value) && value >= 0 ? value : 0;
    if (this._cornerRadius === next) return;
    this._cornerRadius = next;
    this.syncStyle();
  }

  get continuousCorners(): boolean {
    return this._continuousCorners;
  }
  set continuousCorners(value: boolean) {
    const next = Boolean(value);
    if (this._continuousCorners === next) return;
    this._continuousCorners = next;
    this.syncStyle();
  }

  get refraction(): number {
    return this._refraction;
  }
  set refraction(value: number) {
    const next = Number.isFinite(value) ? value : -1;
    if (this._refraction === next) return;
    this._refraction = next;
    this.syncStyle();
  }

  get specular(): number {
    return this._specular;
  }
  set specular(value: number) {
    const next = Number.isFinite(value) ? value : -1;
    if (this._specular === next) return;
    this._specular = next;
    this.syncStyle();
  }

  get interactive(): boolean {
    return this._interactive;
  }
  set interactive(value: boolean) {
    const next = Boolean(value);
    if (this._interactive === next) return;
    this._interactive = next;
    this.syncStyle();
  }

  get mergeGroup(): number {
    return this._mergeGroup;
  }
  set mergeGroup(value: number) {
    this._mergeGroup = Number.isFinite(value) ? value | 0 : 0;
  }

  get mergeSpacing(): number {
    return this._mergeSpacing;
  }
  set mergeSpacing(value: number) {
    this._mergeSpacing = sanitizeMergeSpacing(value);
  }

  get opacity(): number {
    return this._opacity;
  }
  set opacity(value: number) {
    const next = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 1;
    if (this._opacity === next) return;
    this._opacity = next;
    this.syncStyle();
  }

  get glassFlags(): number {
    return encodeGlassFlags(this._interactive, this._continuousCorners);
  }

  connectedCallback(): void {
    this.syncStyle();
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'variant':
        this.variant = parseGlassVariant((newValue ?? 'regular') as GlassVariantInput);
        break;
      case 'tint':
        this.tint = newValue;
        break;
      case 'blur-radius':
        this.blurRadius = newValue === null || newValue.trim() === '' ? null : Number(newValue);
        break;
      case 'corner-radius':
        this.cornerRadius = parseNumAttr(newValue, 16);
        break;
      case 'continuous-corners':
        this.continuousCorners = parseBoolAttr(newValue, true);
        break;
      case 'refraction':
        this.refraction = parseNumAttr(newValue, -1);
        break;
      case 'specular':
        this.specular = parseNumAttr(newValue, -1);
        break;
      case 'interactive':
        this.interactive = parseBoolAttr(newValue, false);
        break;
      case 'merge-group':
        this.mergeGroup = parseNumAttr(newValue, 0);
        break;
      case 'merge-spacing':
        this.mergeSpacing = parseNumAttr(newValue, NvGlassPolicy.glassDefaultMergeSpacingPx);
        break;
      case 'opacity':
        this.opacity = parseNumAttr(newValue, 1);
        break;
    }
  }

  syncStyle(): void {
    const style = (this as unknown as { style?: CSSStyleDeclaration & Record<string, string> }).style;
    if (!style) return;
    const computed = computeGlassStyles({
      variant: this._variant,
      tint: this._tint,
      blurRadius: this._blurRadius,
      cornerRadius: this._cornerRadius,
      continuousCorners: this._continuousCorners,
      refraction: this._refraction,
      specular: this._specular,
      interactive: this._interactive,
      mergeGroup: this._mergeGroup,
      mergeSpacing: this._mergeSpacing,
      opacity: this._opacity,
    });
    if (!style.display) {
      style.display = 'block';
    }
    style.isolation = computed.isolation;
    style.backdropFilter = computed.backdropFilter;
    style.webkitBackdropFilter = computed.backdropFilter;
    style.backgroundColor = computed.backgroundColor;
    style.borderRadius = computed.borderRadius;
    style.boxShadow = computed.boxShadow;
    style.opacity = computed.opacity;
  }
}

export function defineNvGlassElement(tagName = 'nv-glass'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvGlassElement);
  }
}
