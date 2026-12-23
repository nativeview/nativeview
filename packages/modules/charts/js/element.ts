import {
  ChartKind,
  ChartTheme,
  type ChartPalette,
  type ChartSelection,
  type ChartSpec,
  type ChartsClient,
} from '../web/ts/charts_hybrid.generated.ts';

export const NV_CHART_TAG = 'nv-chart';

/**
 * Shared CSS interaction rules matching `nativeview-charts-web`, scoped to Light-DOM `<nv-chart>`.
 */
export const NV_CHART_INTERACTION_CSS = [
  'nv-chart{display:inline-block;}',
  'nv-chart .nv-ch-tip{opacity:0;pointer-events:none;}',
  'nv-chart .nv-ch-rule{opacity:0;}',
  'nv-chart .nv-ch-band:is(:hover,:focus-within) .nv-ch-tip{opacity:1;}',
  'nv-chart .nv-ch-band:is(:hover,:focus-within) .nv-ch-rule{opacity:1;}',
  'nv-chart .nv-ch-band:focus{outline:none;}',
  'nv-chart .nv-ch-tile{outline:none;}',
  'nv-chart .nv-ch-tile text{user-select:none;pointer-events:none;}',
  'nv-chart .nv-ch-tile[role="button"]{cursor:pointer;}',
  'nv-chart .nv-ch-tile:is(:hover,:focus-visible) rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:1.75;stroke-opacity:1;fill-opacity:0.34;}',
  'nv-chart .nv-ch-tile[data-selected="true"] rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:2.25;stroke-opacity:1;fill-opacity:0.38;}',
  'nv-chart[data-nv-chart-kind="heatmap"] .nv-ch-tile[data-selected="true"] rect:first-of-type{fill-opacity:0.42;}',
  'nv-chart .nv-ch-tile[data-selected="true"]:focus-visible{outline:2px solid var(--nv-chart-focus);outline-offset:1px;}',
].join('');

const KIND_ATTR_NAMES: Record<number, string> = {
  [ChartKind.Bar]: 'bar',
  [ChartKind.StackedBar]: 'stacked_bar',
  [ChartKind.Line]: 'line',
  [ChartKind.Area]: 'area',
  [ChartKind.Sparkline]: 'sparkline',
  [ChartKind.Treemap]: 'treemap',
  [ChartKind.Heatmap]: 'heatmap',
};

function defaultDimensionsForKind(kind: ChartKind): readonly [number, number] {
  switch (kind) {
    case ChartKind.Sparkline:
      return [120, 28];
    case ChartKind.Treemap:
      return [640, 360];
    case ChartKind.Heatmap:
      return [640, 240];
    default:
      return [640, 280];
  }
}

/** Formats a packed little-endian `Rgba` u32 (`r | g<<8 | b<<16 | a<<24`) as a CSS color string. */
export function packedRgbaToCss(packed: number): string {
  const r = packed & 0xff;
  const g = (packed >>> 8) & 0xff;
  const b = (packed >>> 16) & 0xff;
  const a = (packed >>> 24) & 0xff;
  if (a === 255) {
    return `rgb(${r} ${g} ${b})`;
  }
  return `rgb(${r} ${g} ${b} / ${(a / 255).toFixed(4)})`;
}

/** Applies all 14 `--nv-chart-*` CSS custom properties from `palette` onto `styleTarget`. */
export function applyChartPaletteVars(
  styleTarget: { setProperty(name: string, value: string): void },
  palette: ChartPalette,
): void {
  styleTarget.setProperty('--nv-chart-bg', packedRgbaToCss(palette.bg));
  styleTarget.setProperty('--nv-chart-surface', packedRgbaToCss(palette.surface));
  styleTarget.setProperty('--nv-chart-grid', packedRgbaToCss(palette.grid));
  styleTarget.setProperty('--nv-chart-axis', packedRgbaToCss(palette.axis));
  styleTarget.setProperty('--nv-chart-text', packedRgbaToCss(palette.text));
  styleTarget.setProperty('--nv-chart-muted', packedRgbaToCss(palette.textMuted));
  styleTarget.setProperty('--nv-chart-focus', packedRgbaToCss(palette.focus));
  styleTarget.setProperty('--nv-chart-threshold', packedRgbaToCss(palette.threshold));
  styleTarget.setProperty('--nv-chart-s0', packedRgbaToCss(palette.series0));
  styleTarget.setProperty('--nv-chart-s1', packedRgbaToCss(palette.series1));
  styleTarget.setProperty('--nv-chart-s2', packedRgbaToCss(palette.series2));
  styleTarget.setProperty('--nv-chart-s3', packedRgbaToCss(palette.series3));
  styleTarget.setProperty('--nv-chart-s4', packedRgbaToCss(palette.series4));
  styleTarget.setProperty('--nv-chart-s5', packedRgbaToCss(palette.series5));
}

const injectedDocuments = new WeakSet<object>();

function ensureInteractionStyles(doc: Document | null | undefined): void {
  if (!doc || injectedDocuments.has(doc)) return;
  injectedDocuments.add(doc);
  if (typeof doc.querySelector === 'function' && doc.querySelector('style[data-nv-chart-styles]')) {
    return;
  }
  if (typeof doc.createElement !== 'function' || !doc.head) return;
  const style = doc.createElement('style');
  style.setAttribute('data-nv-chart-styles', '');
  style.textContent = NV_CHART_INTERACTION_CSS;
  doc.head.appendChild(style);
}

/** Subset of `ChartsClient` used by `NvChartElement` (allows real WASM/native clients or test doubles). */
export type NvChartClientLike = Pick<
  ChartsClient,
  'defaultPalette' | 'renderWebSvg' | 'hitTestChart'
>;

export type NvChartSelectHandler = (selection: ChartSelection) => void;

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM `<nv-chart>` Custom Element backed by `ChartsClient.renderWebSvg` and
 * `ChartsClient.hitTestChart`. Requires zero `NvSceneView` or Shadow DOM.
 */
export class NvChartElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'theme',
    'width',
    'height',
    'interactive',
    'chart-title',
    'aria-label',
  ];

  #client: NvChartClientLike | null = null;
  #spec: ChartSpec | null = null;
  #palette: ChartPalette | null = null;
  #theme: ChartTheme = ChartTheme.Dark;
  #chartTitle = '';
  #ariaLabel = '';
  #width: number | null = null;
  #height: number | null = null;
  #interactive: boolean | null = null;
  #selected: ChartSelection | null = null;
  #onSelect: NvChartSelectHandler | null = null;
  #listenersBound = false;

  readonly #handleClick = (event: Event): void => {
    this.#dispatchSelectionFromEvent(event as MouseEvent);
  };

  readonly #handleKeyDown = (event: Event): void => {
    const key = (event as KeyboardEvent).key;
    if (key !== 'Enter' && key !== ' ') return;
    const hit = this.#resolveTileFromTarget(event.target);
    if (!hit) return;
    event.preventDefault();
    this.#emitSelection(hit);
  };

  get client(): NvChartClientLike | null {
    return this.#client;
  }
  set client(value: NvChartClientLike | null) {
    if (this.#client === value) return;
    this.#client = value;
    this.render();
  }

  get spec(): ChartSpec | null {
    return this.#spec;
  }
  set spec(value: ChartSpec | null) {
    this.#spec = value;
    this.render();
  }

  get palette(): ChartPalette | null {
    return this.#palette;
  }
  set palette(value: ChartPalette | null) {
    this.#palette = value;
    this.#applyPalette();
  }

  get theme(): ChartTheme {
    return this.#theme;
  }
  set theme(value: ChartTheme) {
    if (this.#theme === value) return;
    this.#theme = value;
    this.#applyPalette();
  }

  get chartTitle(): string {
    return this.#chartTitle;
  }
  set chartTitle(value: string) {
    if (this.#chartTitle === value) return;
    this.#chartTitle = value;
    this.render();
  }

  get chartAriaLabel(): string {
    return this.#ariaLabel;
  }
  set chartAriaLabel(value: string) {
    if (this.#ariaLabel === value) return;
    this.#ariaLabel = value;
    this.render();
  }

  get width(): number | null {
    return this.#width;
  }
  set width(value: number | null) {
    if (this.#width === value) return;
    this.#width = value;
    this.render();
  }

  get height(): number | null {
    return this.#height;
  }
  set height(value: number | null) {
    if (this.#height === value) return;
    this.#height = value;
    this.render();
  }

  get interactive(): boolean {
    if (this.#interactive !== null) return this.#interactive;
    return this.#onSelect !== null;
  }
  set interactive(value: boolean | null) {
    if (this.#interactive === value) return;
    this.#interactive = value;
    this.render();
  }

  get selected(): ChartSelection | null {
    return this.#selected;
  }
  set selected(value: ChartSelection | null) {
    const same =
      this.#selected === value ||
      (this.#selected !== null &&
        value !== null &&
        this.#selected.groupIdx === value.groupIdx &&
        this.#selected.itemIdx === value.itemIdx);
    if (same) return;
    this.#selected = value;
    this.render();
  }

  get onSelect(): NvChartSelectHandler | null {
    return this.#onSelect;
  }
  set onSelect(value: NvChartSelectHandler | null) {
    const prevInteractive = this.interactive;
    this.#onSelect = value;
    if (this.interactive !== prevInteractive) {
      this.render();
    }
  }

  connectedCallback(): void {
    ensureInteractionStyles(this.ownerDocument);
    if (!this.#listenersBound && typeof this.addEventListener === 'function') {
      this.addEventListener('click', this.#handleClick);
      this.addEventListener('keydown', this.#handleKeyDown);
      this.#listenersBound = true;
    }
    this.render();
  }

  disconnectedCallback(): void {
    if (this.#listenersBound && typeof this.removeEventListener === 'function') {
      this.removeEventListener('click', this.#handleClick);
      this.removeEventListener('keydown', this.#handleKeyDown);
      this.#listenersBound = false;
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'theme':
        this.#theme = newValue === 'light' ? ChartTheme.Light : ChartTheme.Dark;
        this.#applyPalette();
        break;
      case 'width': {
        const parsed = newValue !== null ? Number(newValue) : NaN;
        this.#width = Number.isFinite(parsed) && parsed > 0 ? parsed : null;
        this.render();
        break;
      }
      case 'height': {
        const parsed = newValue !== null ? Number(newValue) : NaN;
        this.#height = Number.isFinite(parsed) && parsed > 0 ? parsed : null;
        this.render();
        break;
      }
      case 'interactive':
        this.#interactive = newValue !== null && newValue !== 'false';
        this.render();
        break;
      case 'chart-title':
        this.#chartTitle = newValue ?? '';
        this.render();
        break;
      case 'aria-label':
        this.#ariaLabel = newValue ?? '';
        this.render();
        break;
    }
  }

  /** Re-renders the Light-DOM `<svg>` and `--nv-chart-*` CSS custom properties. */
  render(): void {
    const client = this.#client;
    const spec = this.#spec;
    if (!client || !spec) {
      this.innerHTML = '';
      if (typeof this.removeAttribute === 'function') {
        this.removeAttribute('data-nv-chart-kind');
      }
      return;
    }

    const [defW, defH] = defaultDimensionsForKind(spec.kind);
    const width = this.#width !== null && Number.isFinite(this.#width) && this.#width > 0 ? this.#width : defW;
    const height = this.#height !== null && Number.isFinite(this.#height) && this.#height > 0 ? this.#height : defH;

    this.#applyPalette();
    if (typeof this.setAttribute === 'function') {
      this.setAttribute('data-nv-chart-kind', KIND_ATTR_NAMES[spec.kind] ?? 'bar');
    }

    const aria = this.#ariaLabel || this.#chartTitle;
    const svg = client.renderWebSvg(spec, this.#chartTitle, aria, width, height, {
      interactive: this.interactive,
      selected: this.#selected,
    });
    this.innerHTML = svg;
  }

  /** Hit-tests `(x, y)` in element-local CSS pixels using `ChartsClient.hitTestChart`. */
  hitTest(x: number, y: number): ChartSelection | null {
    const client = this.#client;
    const spec = this.#spec;
    if (!client || !spec) return null;
    const [defW, defH] = defaultDimensionsForKind(spec.kind);
    const width = this.#width !== null && Number.isFinite(this.#width) && this.#width > 0 ? this.#width : defW;
    const height = this.#height !== null && Number.isFinite(this.#height) && this.#height > 0 ? this.#height : defH;
    return client.hitTestChart(spec, width, height, x, y);
  }

  #applyPalette(): void {
    if (!this.style || typeof this.style.setProperty !== 'function') return;
    const resolved = this.#palette ?? (this.#client ? this.#client.defaultPalette(this.#theme) : null);
    if (resolved) {
      applyChartPaletteVars(this.style, resolved);
    }
  }

  #resolveTileFromTarget(target: EventTarget | null): ChartSelection | null {
    const el = target as { closest?: (sel: string) => Element | null } | null;
    if (!el || typeof el.closest !== 'function') return null;
    const tile = el.closest('[data-nv-chart-item]');
    if (!tile) return null;
    const rawGroup = tile.getAttribute('data-nv-chart-group');
    const rawItem = tile.getAttribute('data-nv-chart-item');
    if (rawGroup === null || rawItem === null) return null;
    const groupIdx = Number(rawGroup);
    const itemIdx = Number(rawItem);
    if (!Number.isInteger(groupIdx) || !Number.isInteger(itemIdx) || groupIdx < 0 || itemIdx < 0) {
      return null;
    }
    return { groupIdx, itemIdx };
  }

  #dispatchSelectionFromEvent(event: MouseEvent): void {
    const fromTile = this.#resolveTileFromTarget(event.target);
    if (fromTile) {
      this.#emitSelection(fromTile);
      return;
    }
    if (!this.interactive || typeof this.getBoundingClientRect !== 'function') return;
    if (typeof event.clientX !== 'number' || typeof event.clientY !== 'number') return;
    const rect = this.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return;
    const spec = this.#spec;
    if (!spec) return;
    const [defW, defH] = defaultDimensionsForKind(spec.kind);
    const vbW = this.#width !== null && this.#width > 0 ? this.#width : defW;
    const vbH = this.#height !== null && this.#height > 0 ? this.#height : defH;
    const x = ((event.clientX - rect.left) / rect.width) * vbW;
    const y = ((event.clientY - rect.top) / rect.height) * vbH;
    const hit = this.hitTest(x, y);
    if (hit) {
      this.#emitSelection(hit);
    }
  }

  #emitSelection(selection: ChartSelection): void {
    this.#onSelect?.(selection);
    if (typeof this.dispatchEvent === 'function' && typeof CustomEvent !== 'undefined') {
      this.dispatchEvent(
        new CustomEvent<ChartSelection>('nv-select', {
          detail: selection,
          bubbles: true,
          composed: true,
        }),
      );
    }
  }
}

/**
 * Registers `<nv-chart>` (or `tagName`) in `customElements` idempotently.
 * Safe to call in SSR/Node environments where `customElements` is undefined.
 */
export function defineNvChartElement(tagName: string = NV_CHART_TAG): typeof NvChartElement {
  if (typeof customElements !== 'undefined' && !customElements.get(tagName)) {
    customElements.define(tagName, NvChartElement);
  }
  return NvChartElement;
}
