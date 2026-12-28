import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  AxisFormat,
  AxisScale,
  ChartColorSlot,
  ChartKind,
  ChartTheme,
  TreemapWeighting,
  type ChartPalette,
  type ChartSelection,
  type ChartSpec,
  type WebSvgOptions,
} from '../../web/ts/charts_hybrid.generated.ts';
import {
  NV_CHART_TAG,
  NvChartElement,
  applyChartPaletteVars,
  defineNvChartElement,
  packedRgbaToCss,
  type NvChartClientLike,
} from '../element.ts';
import { createNvChart, syncNvChartElement } from '../react.ts';

function packRgba(r: number, g: number, b: number, a = 255): number {
  return ((r & 0xff) | ((g & 0xff) << 8) | ((b & 0xff) << 16) | ((a & 0xff) << 24)) >>> 0;
}

const DARK_PALETTE: ChartPalette = {
  bg: packRgba(9, 9, 11),
  surface: packRgba(24, 24, 27),
  grid: packRgba(63, 63, 70, 128),
  axis: packRgba(113, 113, 122),
  text: packRgba(244, 244, 245),
  textMuted: packRgba(161, 161, 170),
  focus: packRgba(56, 189, 248),
  threshold: packRgba(245, 158, 11),
  series0: packRgba(56, 189, 248),
  series1: packRgba(52, 211, 153),
  series2: packRgba(251, 191, 36),
  series3: packRgba(167, 139, 250),
  series4: packRgba(251, 113, 133),
  series5: packRgba(148, 163, 184),
};

const LIGHT_PALETTE: ChartPalette = {
  ...DARK_PALETTE,
  bg: packRgba(255, 255, 255),
};

function makeHeatmapSpec(): ChartSpec {
  return {
    kind: ChartKind.Heatmap,
    horizontal: false,
    showGrid: false,
    showAxes: false,
    showLegend: false,
    showBarLabels: false,
    showCrosshair: false,
    yScale: AxisScale.Linear,
    yFormat: AxisFormat.Auto,
    y2Scale: AxisScale.Linear,
    y2Format: AxisFormat.Auto,
    weighting: TreemapWeighting.Sqrt,
    yMin: null,
    yMax: null,
    y2Min: null,
    y2Max: null,
    innerRadiusRatio: 0,
    paddingAngle: 0,
    centerMetric: '',
    centerLabel: '',
    xTitle: '',
    yTitle: '',
    y2Title: '',
    xLabels: ['Mon', 'Tue'],
    yLabels: ['API', 'DB'],
    series: [],
    referenceLines: [],
    treemapGroups: [],
    heatmapCells: [
      { row: 0, col: 0, value: 12, colorSlot: ChartColorSlot.Series0, label: '12' },
      { row: 0, col: 1, value: 41, colorSlot: ChartColorSlot.Series1, label: '41' },
    ],
  };
}

interface MockStyle {
  props: Map<string, string>;
  setProperty(name: string, value: string): void;
}

function attachMockDom(el: NvChartElement) {
  const attrs = new Map<string, string>();
  const listeners = new Map<string, Set<(e: Event) => void>>();
  const dispatched: Event[] = [];
  const style: MockStyle = {
    props: new Map(),
    setProperty(name: string, value: string) {
      this.props.set(name, value);
    },
  };

  Object.defineProperties(el, {
    style: { value: style, configurable: true },
    innerHTML: { value: '', writable: true, configurable: true },
    setAttribute: {
      value: (k: string, v: string) => attrs.set(k, v),
      configurable: true,
    },
    removeAttribute: {
      value: (k: string) => attrs.delete(k),
      configurable: true,
    },
    getAttribute: {
      value: (k: string) => attrs.get(k) ?? null,
      configurable: true,
    },
    addEventListener: {
      value: (type: string, fn: (e: Event) => void) => {
        let set = listeners.get(type);
        if (!set) {
          set = new Set();
          listeners.set(type, set);
        }
        set.add(fn);
      },
      configurable: true,
    },
    removeEventListener: {
      value: (type: string, fn: (e: Event) => void) => {
        listeners.get(type)?.delete(fn);
      },
      configurable: true,
    },
    dispatchEvent: {
      value: (event: Event) => {
        dispatched.push(event);
        return true;
      },
      configurable: true,
    },
    getBoundingClientRect: {
      value: () => ({ left: 10, top: 20, width: 320, height: 180 }),
      configurable: true,
    },
  });

  return { attrs, listeners, dispatched, style };
}

test('packedRgbaToCss and applyChartPaletteVars emit all 14 --nv-chart-* CSS custom properties', () => {
  assert.equal(packedRgbaToCss(packRgba(56, 189, 248, 255)), 'rgb(56 189 248)');
  assert.ok(/^rgb\(63 63 70 \/ 0\.50\d+\)$/.test(packedRgbaToCss(packRgba(63, 63, 70, 128))));

  const props = new Map<string, string>();
  applyChartPaletteVars(
    {
      setProperty(k, v) {
        props.set(k, v);
      },
    },
    DARK_PALETTE,
  );
  assert.equal(props.size, 14);
  assert.equal(props.get('--nv-chart-bg'), 'rgb(9 9 11)');
  assert.equal(props.get('--nv-chart-s0'), 'rgb(56 189 248)');
  assert.equal(props.get('--nv-chart-muted'), 'rgb(161 161 170)');
});

test('NvChartElement renders Light-DOM SVG, applies palette vars, and dispatches tile & coordinate selection', () => {
  assert.equal(defineNvChartElement(), NvChartElement);

  const calls: Array<{
    title: string;
    aria: string;
    w: number;
    h: number;
    opts: WebSvgOptions;
  }> = [];
  const hitCalls: Array<{ w: number; h: number; x: number; y: number }> = [];

  const mockClient: NvChartClientLike = {
    defaultPalette(theme: ChartTheme): ChartPalette {
      return theme === ChartTheme.Light ? LIGHT_PALETTE : DARK_PALETTE;
    },
    renderWebSvg(
      _spec: ChartSpec,
      title: string,
      ariaLabel: string,
      width: number,
      height: number,
      options: WebSvgOptions,
    ): string {
      calls.push({ title, aria: ariaLabel, w: width, h: height, opts: options });
      return `<svg viewBox="0 0 ${width} ${height}" data-selected="${options.selected ? 'true' : 'false'}"></svg>`;
    },
    hitTestChart(
      _spec: ChartSpec,
      width: number,
      height: number,
      x: number,
      y: number,
    ): ChartSelection | null {
      hitCalls.push({ w: width, h: height, x, y });
      return x >= 0 && y >= 0 ? { groupIdx: 0, itemIdx: 1 } : null;
    },
  };

  const el = new NvChartElement();
  const dom = attachMockDom(el);
  const selections: ChartSelection[] = [];

  el.connectedCallback();
  el.client = mockClient;
  el.width = 320;
  el.height = 180;
  el.chartTitle = 'Errors';
  el.onSelect = (sel) => selections.push(sel);
  el.spec = makeHeatmapSpec();

  assert.equal(dom.attrs.get('data-nv-chart-kind'), 'heatmap');
  assert.equal(dom.style.props.get('--nv-chart-bg'), 'rgb(9 9 11)');
  assert.ok(el.innerHTML.includes('<svg viewBox="0 0 320 180"'));
  assert.equal(calls.at(-1)?.opts.interactive, true);

  // Switch theme to light -> updates CSS var without breaking SVG
  el.theme = ChartTheme.Light;
  assert.equal(dom.style.props.get('--nv-chart-bg'), 'rgb(255 255 255)');

  // Click on a rendered [data-nv-chart-item] tile -> dispatches onSelect and nv-select CustomEvent
  const mockTile = {
    getAttribute(k: string) {
      if (k === 'data-nv-chart-group') return '0';
      if (k === 'data-nv-chart-item') return '1';
      return null;
    },
  };
  const clickListeners = [...(dom.listeners.get('click') ?? [])];
  assert.equal(clickListeners.length, 1);
  clickListeners[0]({
    target: {
      closest: (sel: string) => (sel === '[data-nv-chart-item]' ? mockTile : null),
    },
  } as unknown as Event);

  assert.deepEqual(selections, [{ groupIdx: 0, itemIdx: 1 }]);
  assert.equal(dom.dispatched.length, 1);
  assert.equal(dom.dispatched[0].type, 'nv-select');

  // Fallback coordinate click -> delegates to client.hitTestChart
  clickListeners[0]({
    target: { closest: () => null },
    clientX: 170,
    clientY: 110,
  } as unknown as Event);
  assert.equal(hitCalls.length, 1);
  assert.deepEqual(hitCalls[0], { w: 320, h: 180, x: 160, y: 90 });
  assert.equal(selections.length, 2);

  el.disconnectedCallback();
  assert.equal(dom.listeners.get('click')?.size, 0);
});

test('createNvChart produces a zero-dep React component syncing props to NvChartElement', () => {
  const captured: Array<{ type: string; props: Record<string, unknown> | null }> = [];
  const NvChart = createNvChart({
    createElement(type, props) {
      captured.push({ type, props });
      return { type, props };
    },
  });

  const mockClient: NvChartClientLike = {
    defaultPalette: () => DARK_PALETTE,
    renderWebSvg: () => '<svg></svg>',
    hitTestChart: () => null,
  };
  const spec = makeHeatmapSpec();
  const element = NvChart({
    client: mockClient,
    spec,
    title: 'Latency',
    width: 400,
    height: 200,
    className: 'chart-card',
  });

  assert.equal(element.type, NV_CHART_TAG);
  assert.equal(captured[0].props?.className, 'chart-card');

  const hostEl = new NvChartElement();
  attachMockDom(hostEl);
  const refFn = captured[0].props?.ref as (el: NvChartElement | null) => void;
  refFn(hostEl);
  assert.equal(hostEl.chartTitle, 'Latency');
  assert.equal(hostEl.width, 400);
  assert.equal(hostEl.height, 200);
  assert.equal(hostEl.innerHTML, '<svg></svg>');

  // Direct syncNvChartElement clears SVG when spec becomes null
  syncNvChartElement(hostEl, { client: mockClient, spec: null });
  assert.equal(hostEl.innerHTML, '');

  // StackedBar uses kebab-case 'stacked-bar' matching Rust ChartKind::as_str().
  const sb = makeHeatmapSpec();
  sb.kind = ChartKind.StackedBar;
  hostEl.spec = sb;
  assert.equal(hostEl.getAttribute('data-nv-chart-kind'), 'stacked-bar');
});
