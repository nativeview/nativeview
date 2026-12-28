import {
  ChartKind,
  ChartTheme,
  type ChartPalette,
  type ChartSelection,
  type ChartSpec,
  type ChartsClient,
} from '../web/ts/charts_hybrid.generated.ts';

export const NV_CHART_TAG = 'nv-chart';

/** Shared CSS interaction rules matching `nativeview-charts-web`, scoped to Light-DOM `<nv-chart>`. */
export const NV_CHART_INTERACTION_CSS = [
  'nv-chart{display:inline-block;}',
  'nv-chart :is(.nv-ch-tip,.nv-ch-rule){opacity:0;}',
  'nv-chart .nv-ch-tip{pointer-events:none;}',
  'nv-chart:not([data-nv-band-active="true"]) .nv-ch-band:is(:hover,:focus-within) :is(.nv-ch-tip,.nv-ch-rule){opacity:1;}',
  'nv-chart :is(.nv-ch-band,.nv-ch-tip-band)[data-hovered="true"] :is(.nv-ch-tip,.nv-ch-rule){opacity:1;}',
  'nv-chart :is(.nv-ch-band:focus,.nv-ch-tile){outline:none;}',
  'nv-chart .nv-ch-tile text{user-select:none;pointer-events:none;}',
  'nv-chart .nv-ch-tile[role="button"]{cursor:pointer;}',
  'nv-chart .nv-ch-tile:is(:hover,:focus-visible,[data-hovered="true"]) rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:1.75;stroke-opacity:1;}',
  'nv-chart:is([data-nv-chart-kind="treemap"],[data-nv-chart-kind="heatmap"]) .nv-ch-tile:is(:hover,:focus-visible,[data-hovered="true"]) rect:first-of-type{fill-opacity:0.34;}',
  'nv-chart circle.nv-ch-tile:is(:hover,:focus-visible,[data-hovered="true"]){stroke:var(--nv-chart-focus);stroke-width:2;fill:var(--nv-chart-surface);}',
  'nv-chart .nv-ch-slice:is(:hover,:focus-visible,[data-hovered="true"]) :is(path,circle){stroke:var(--nv-chart-focus);stroke-width:1.75;filter:brightness(1.08);}',
  'nv-chart .nv-ch-tile[data-selected="true"] rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:2.25;stroke-opacity:1;}',
  'nv-chart circle.nv-ch-tile[data-selected="true"]{stroke:var(--nv-chart-focus);stroke-width:2.25;fill:var(--nv-chart-surface);}',
  'nv-chart .nv-ch-slice[data-selected="true"] :is(path,circle){stroke:var(--nv-chart-focus);stroke-width:2.25;}',
  'nv-chart[data-nv-chart-kind="treemap"] .nv-ch-tile[data-selected="true"] rect:first-of-type{fill-opacity:0.38;}',
  'nv-chart[data-nv-chart-kind="heatmap"] .nv-ch-tile[data-selected="true"] rect:first-of-type{fill-opacity:0.42;}',
  'nv-chart .nv-ch-tile[data-selected="true"]:focus-visible{outline:2px solid var(--nv-chart-focus);outline-offset:1px;}',
].join('');

const KIND_ATTR_NAMES: Record<number, string> = {
  [ChartKind.Bar]: 'bar',
  [ChartKind.StackedBar]: 'stacked-bar',
  [ChartKind.Line]: 'line',
  [ChartKind.Area]: 'area',
  [ChartKind.Sparkline]: 'sparkline',
  [ChartKind.Treemap]: 'treemap',
  [ChartKind.Heatmap]: 'heatmap',
  [ChartKind.Pie]: 'pie',
  [ChartKind.Donut]: 'donut',
  [ChartKind.Composed]: 'composed',
};

const DEFAULT_DIMS: Partial<Record<ChartKind, readonly [number, number]>> = {
  [ChartKind.Sparkline]: [120, 28],
  [ChartKind.Treemap]: [640, 360],
  [ChartKind.Heatmap]: [640, 240],
  [ChartKind.Pie]: [280, 280],
  [ChartKind.Donut]: [280, 280],
};

/** Formats a packed little-endian `Rgba` u32 (`r | g<<8 | b<<16 | a<<24`) as a CSS color string. */
export function packedRgbaToCss(packed: number): string {
  const r = packed & 0xff, g = (packed >>> 8) & 0xff, b = (packed >>> 16) & 0xff, a = (packed >>> 24) & 0xff;
  return a === 255 ? `rgb(${r} ${g} ${b})` : `rgb(${r} ${g} ${b} / ${(a / 255).toFixed(4)})`;
}

const PALETTE_KEYS: readonly (readonly [string, keyof ChartPalette])[] = [
  ['--nv-chart-bg', 'bg'], ['--nv-chart-surface', 'surface'], ['--nv-chart-grid', 'grid'],
  ['--nv-chart-axis', 'axis'], ['--nv-chart-text', 'text'], ['--nv-chart-muted', 'textMuted'],
  ['--nv-chart-focus', 'focus'], ['--nv-chart-threshold', 'threshold'],
  ['--nv-chart-s0', 'series0'], ['--nv-chart-s1', 'series1'], ['--nv-chart-s2', 'series2'],
  ['--nv-chart-s3', 'series3'], ['--nv-chart-s4', 'series4'], ['--nv-chart-s5', 'series5'],
];

/** Applies all 14 `--nv-chart-*` CSS custom properties from `palette` onto `styleTarget`. */
export function applyChartPaletteVars(
  styleTarget: { setProperty(name: string, value: string): void },
  palette: ChartPalette,
): void {
  for (const [cssVar, key] of PALETTE_KEYS) styleTarget.setProperty(cssVar, packedRgbaToCss(palette[key]));
}

const injectedDocuments = new WeakSet<object>();

function ensureInteractionStyles(doc: Document | null | undefined): void {
  if (!doc || injectedDocuments.has(doc)) return;
  injectedDocuments.add(doc);
  if (typeof doc.querySelector === 'function' && doc.querySelector('style[data-nv-chart-styles]')) return;
  if (typeof doc.createElement !== 'function' || !doc.head) return;
  const style = doc.createElement('style');
  style.setAttribute('data-nv-chart-styles', '');
  style.textContent = NV_CHART_INTERACTION_CSS;
  doc.head.appendChild(style);
}

/** Subset of `ChartsClient` used by `NvChartElement` (allows real WASM/native clients or test doubles). */
export type NvChartClientLike = Pick<ChartsClient, 'defaultPalette' | 'renderWebSvg' | 'hitTestChart'>;
export type NvChartSelectHandler = (selection: ChartSelection) => void;

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined' ? HTMLElement : (class {} as unknown as typeof HTMLElement);

/** Light-DOM `<nv-chart>` Custom Element backed by `ChartsClient.renderWebSvg` and `hitTestChart`. */
export class NvChartElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'theme', 'width', 'height', 'interactive', 'chart-title', 'aria-label',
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
  #pointerHoveredBand: number | null = null;
  #focusedBand: number | null = null;
  #controlledHoveredBand: number | null = null;

  readonly #handleClick = (e: Event): void => this.#dispatchSelectionFromEvent(e as MouseEvent);
  readonly #handleKeyDown = (e: Event): void => {
    if (!this.interactive) return;
    const key = (e as KeyboardEvent).key;
    if (key !== 'Enter' && key !== ' ') return;
    const hit = this.#resolveTileFromTarget(e.target);
    if (!hit) return;
    e.preventDefault();
    this.#emitSelection(hit);
  };
  readonly #handlePointerOver = (e: Event): void => {
    this.#pointerHoveredBand = this.#resolveBandIndexFromTarget(e.target);
    this.#syncEffectiveBandHover();
  };
  readonly #handlePointerOut = (e: Event): void => {
    const rt = (e as MouseEvent).relatedTarget as Node | null;
    if (!rt || (typeof this.contains === 'function' && !this.contains(rt))) {
      this.#pointerHoveredBand = null;
      this.#syncEffectiveBandHover();
    }
  };
  readonly #handleFocusIn = (e: Event): void => {
    this.#focusedBand = this.#resolveBandIndexFromTarget(e.target);
    this.#syncEffectiveBandHover();
  };
  readonly #handleFocusOut = (e: Event): void => {
    const rt = (e as FocusEvent).relatedTarget as Node | null;
    if (!rt || (typeof this.contains === 'function' && !this.contains(rt))) {
      this.#focusedBand = null;
      this.#syncEffectiveBandHover();
    }
  };

  get client(): NvChartClientLike | null { return this.#client; }
  set client(v: NvChartClientLike | null) { if (this.#client !== v) { this.#client = v; this.render(); } }
  get spec(): ChartSpec | null { return this.#spec; }
  set spec(v: ChartSpec | null) { this.#spec = v; this.render(); }
  get palette(): ChartPalette | null { return this.#palette; }
  set palette(v: ChartPalette | null) { this.#palette = v; this.#applyPalette(); }
  get theme(): ChartTheme { return this.#theme; }
  set theme(v: ChartTheme) { if (this.#theme !== v) { this.#theme = v; this.#applyPalette(); } }
  get chartTitle(): string { return this.#chartTitle; }
  set chartTitle(v: string) { if (this.#chartTitle !== v) { this.#chartTitle = v; this.render(); } }
  get chartAriaLabel(): string { return this.#ariaLabel; }
  set chartAriaLabel(v: string) { if (this.#ariaLabel !== v) { this.#ariaLabel = v; this.render(); } }
  get width(): number | null { return this.#width; }
  set width(v: number | null) { if (this.#width !== v) { this.#width = v; this.render(); } }
  get height(): number | null { return this.#height; }
  set height(v: number | null) { if (this.#height !== v) { this.#height = v; this.render(); } }
  get interactive(): boolean { return this.#interactive !== null ? this.#interactive : this.#onSelect !== null; }
  set interactive(v: boolean | null) { if (this.#interactive !== v) { this.#interactive = v; this.render(); } }
  get selected(): ChartSelection | null { return this.#selected; }
  set selected(v: ChartSelection | null) {
    const prev = this.#selected;
    if (prev === v || (prev && v && prev.groupIdx === v.groupIdx && prev.itemIdx === v.itemIdx)) return;
    this.#selected = v;
    this.render();
  }
  get onSelect(): NvChartSelectHandler | null { return this.#onSelect; }
  set onSelect(v: NvChartSelectHandler | null) {
    const prev = this.interactive;
    this.#onSelect = v;
    if (this.interactive !== prev) this.render();
  }

  #bindListeners(bind: boolean): void {
    const fn = bind ? this.addEventListener : this.removeEventListener;
    if (this.#listenersBound === bind || typeof fn !== 'function') return;
    const pairs: readonly [string, (e: Event) => void][] = [
      ['click', this.#handleClick], ['keydown', this.#handleKeyDown],
      ['pointerover', this.#handlePointerOver], ['pointerout', this.#handlePointerOut],
      ['focusin', this.#handleFocusIn], ['focusout', this.#handleFocusOut],
    ];
    for (const [ev, handler] of pairs) fn.call(this, ev, handler);
    this.#listenersBound = bind;
  }

  connectedCallback(): void {
    ensureInteractionStyles(this.ownerDocument);
    this.#bindListeners(true);
    this.render();
  }

  disconnectedCallback(): void { this.#bindListeners(false); }

  attributeChangedCallback(name: string, _old: string | null, val: string | null): void {
    if (name === 'theme') {
      this.#theme = val === 'light' ? ChartTheme.Light : ChartTheme.Dark;
      this.#applyPalette();
      return;
    }
    if (name === 'width' || name === 'height') {
      const n = val !== null ? Number(val) : NaN;
      const parsed = Number.isFinite(n) && n > 0 ? n : null;
      if (name === 'width') this.#width = parsed; else this.#height = parsed;
    } else if (name === 'interactive') {
      this.#interactive = val !== null && val !== 'false';
    } else if (name === 'chart-title') {
      this.#chartTitle = val ?? '';
    } else if (name === 'aria-label') {
      this.#ariaLabel = val ?? '';
    } else {
      return;
    }
    this.render();
  }

  #resolveDims(kind: ChartKind): readonly [number, number] {
    const [defW, defH] = DEFAULT_DIMS[kind] ?? [640, 280];
    const w = this.#width !== null && Number.isFinite(this.#width) && this.#width > 0 ? this.#width : defW;
    const h = this.#height !== null && Number.isFinite(this.#height) && this.#height > 0 ? this.#height : defH;
    return [w, h];
  }

  /** Re-renders the Light-DOM `<svg>` and `--nv-chart-*` CSS custom properties. */
  render(): void {
    const client = this.#client, spec = this.#spec;
    if (!client || !spec) {
      this.innerHTML = '';
      if (typeof this.removeAttribute === 'function') this.removeAttribute('data-nv-chart-kind');
      return;
    }
    const [width, height] = this.#resolveDims(spec.kind);
    this.#applyPalette();
    if (typeof this.setAttribute === 'function') {
      this.setAttribute('data-nv-chart-kind', KIND_ATTR_NAMES[spec.kind] ?? 'bar');
    }
    this.innerHTML = client.renderWebSvg(spec, this.#chartTitle, this.#ariaLabel || this.#chartTitle, width, height, {
      interactive: this.interactive,
      selected: this.#selected,
    });
    this.#pointerHoveredBand = null;
    this.#focusedBand = null;
    if (typeof this.querySelector === 'function') {
      const pre = this.querySelector('.nv-ch-band[data-hovered="true"]');
      const raw = pre ? pre.getAttribute('data-band-index') : null;
      const parsed = raw !== null ? Number(raw) : NaN;
      this.#controlledHoveredBand = Number.isInteger(parsed) && parsed >= 0 ? parsed : null;
      this.#syncEffectiveBandHover();
    }
  }

  /** Hit-tests `(x, y)` in element-local CSS pixels using `ChartsClient.hitTestChart`. */
  hitTest(x: number, y: number): ChartSelection | null {
    if (!this.#client || !this.#spec) return null;
    const [w, h] = this.#resolveDims(this.#spec.kind);
    return this.#client.hitTestChart(this.#spec, w, h, x, y);
  }

  #applyPalette(): void {
    if (!this.style || typeof this.style.setProperty !== 'function') return;
    const resolved = this.#palette ?? (this.#client ? this.#client.defaultPalette(this.#theme) : null);
    if (resolved) applyChartPaletteVars(this.style, resolved);
  }

  #resolveTileFromTarget(target: EventTarget | null): ChartSelection | null {
    const el = target as { closest?: (sel: string) => Element | null } | null;
    const tile = el && typeof el.closest === 'function' ? el.closest('[data-nv-chart-item]') : null;
    if (!tile) return null;
    const g = Number(tile.getAttribute('data-nv-chart-group') ?? NaN);
    const i = Number(tile.getAttribute('data-nv-chart-item') ?? NaN);
    return Number.isInteger(g) && Number.isInteger(i) && g >= 0 && i >= 0 ? { groupIdx: g, itemIdx: i } : null;
  }

  #resolveBandIndexFromTarget(target: EventTarget | null): number | null {
    const fromTile = this.#resolveTileFromTarget(target);
    if (fromTile) return fromTile.itemIdx;
    const el = target as { closest?: (sel: string) => Element | null } | null;
    const band = el && typeof el.closest === 'function' ? el.closest('.nv-ch-band[data-band-index]') : null;
    const idx = band ? Number(band.getAttribute('data-band-index') ?? NaN) : NaN;
    return Number.isInteger(idx) && idx >= 0 ? idx : null;
  }

  #syncEffectiveBandHover(): void {
    const itemIdx = this.#pointerHoveredBand ?? this.#focusedBand ?? this.#controlledHoveredBand;
    if (typeof this.querySelector !== 'function') return;
    for (const cls of ['.nv-ch-band', '.nv-ch-tip-band']) {
      const prev = this.querySelector(`${cls}[data-hovered="true"]`);
      if (prev) prev.removeAttribute('data-hovered');
      if (itemIdx !== null) {
        const next = this.querySelector(`${cls}[data-band-index="${itemIdx}"]`);
        if (next) next.setAttribute('data-hovered', 'true');
      }
    }
    if (itemIdx !== null) {
      if (typeof this.setAttribute === 'function') this.setAttribute('data-nv-band-active', 'true');
    } else if (typeof this.removeAttribute === 'function') {
      this.removeAttribute('data-nv-band-active');
    }
  }

  #dispatchSelectionFromEvent(event: MouseEvent): void {
    if (!this.interactive) return;
    const fromTile = this.#resolveTileFromTarget(event.target);
    if (fromTile) { this.#emitSelection(fromTile); return; }
    if (!this.#spec || typeof this.getBoundingClientRect !== 'function') return;
    if (typeof event.clientX !== 'number' || typeof event.clientY !== 'number') return;
    const rect = this.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return;
    const [vbW, vbH] = this.#resolveDims(this.#spec.kind);
    const scale = Math.min(rect.width / vbW, rect.height / vbH);
    const ox = (rect.width - vbW * scale) * 0.5, oy = (rect.height - vbH * scale) * 0.5;
    const hit = this.hitTest(scale > 0 ? (event.clientX - rect.left - ox) / scale : 0, scale > 0 ? (event.clientY - rect.top - oy) / scale : 0);
    if (hit) this.#emitSelection(hit);
  }

  #emitSelection(selection: ChartSelection): void {
    this.#onSelect?.(selection);
    if (typeof this.dispatchEvent === 'function' && typeof CustomEvent !== 'undefined') {
      this.dispatchEvent(new CustomEvent<ChartSelection>('nv-select', { detail: selection, bubbles: true, composed: true }));
    }
  }
}

/** Registers `<nv-chart>` (or `tagName`) in `customElements` idempotently. */
export function defineNvChartElement(tagName: string = NV_CHART_TAG): typeof NvChartElement {
  if (typeof customElements !== 'undefined' && !customElements.get(tagName)) {
    customElements.define(tagName, NvChartElement);
  }
  return NvChartElement;
}
