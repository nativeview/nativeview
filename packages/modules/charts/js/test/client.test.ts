import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  AxisFormat,
  AxisScale,
  ChartAxis,
  ChartColorSlot,
  ChartKind,
  ChartSeriesKind,
  ChartTheme,
  ChartYAxis,
  ChartsClient,
  TreemapWeighting,
  loadChartsWasm,
  type ChartSpec,
} from '../index.ts';

function makeBarSpec(): ChartSpec {
  return {
    kind: ChartKind.Bar,
    horizontal: false,
    showGrid: true,
    showAxes: true,
    showLegend: true,
    showBarLabels: false,
    showCrosshair: false,
    yScale: AxisScale.Linear,
    yFormat: AxisFormat.Number,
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
    xTitle: 'Quarter',
    yTitle: 'USD',
    y2Title: '',
    xLabels: ['Q1', 'Q2', 'Q3', 'Q4'],
    yLabels: [],
    series: [
      {
        name: 'Revenue',
        colorSlot: ChartColorSlot.Series0,
        areaFill: false,
        dashed: false,
        kind: ChartSeriesKind.Inherit,
        yAxis: ChartYAxis.Left,
        smooth: false,
        points: [
          { x: 0, y: 42, label: '', colorSlot: null },
          { x: 1, y: 58, label: '', colorSlot: null },
          { x: 2, y: 71, label: '', colorSlot: null },
          { x: 3, y: 84, label: '', colorSlot: null },
        ],
      },
    ],
    referenceLines: [
      {
        axis: ChartAxis.Y,
        value: 75,
        colorSlot: ChartColorSlot.Threshold,
        dashed: true,
        label: 'Goal',
      },
    ],
    treemapGroups: [],
    heatmapCells: [],
  };
}

test('ChartsClient.fromWasm + WasmServiceRouter execute live Rust DirectChartsEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_CHARTS_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_charts.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build charts --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadChartsWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = ChartsClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      const dark = client.defaultPalette(ChartTheme.Dark);
      const light = client.defaultPalette(ChartTheme.Light);
      assert.notEqual(dark.bg, light.bg);

      const vis = client.tileLabelVisibility(80, 48, true);
      assert.equal(vis.showLabel, true);
      assert.equal(vis.showDetail, true);
      assert.equal(client.tileLabelVisibility(20, 12, true).showLabel, false);

      const bar = makeBarSpec();
      const svgDark = client.renderStandaloneSvgThemed(bar, ChartTheme.Dark, 640, 320);
      assert.ok(svgDark.startsWith('<svg '));
      assert.ok(svgDark.endsWith('</svg>'));
      assert.ok(svgDark.includes('Revenue'));
      assert.ok(svgDark.includes('Goal'));

      const svgLight = client.renderStandaloneSvg(bar, light, 640, 320);
      assert.ok(svgLight.includes('#ffffff'));

      const hm: ChartSpec = {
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
          { row: 1, col: 1, value: 41, colorSlot: ChartColorSlot.Series2, label: '41' },
        ],
      };
      const webSvg = client.renderWebSvg(hm, 'Errors', 'Service errors', 320, 180, {
        interactive: true,
        selected: { groupIdx: 1, itemIdx: 1 },
      });
      assert.ok(webSvg.includes('var(--nv-chart-'));
      assert.ok(webSvg.includes('data-selected="true"'));

      const layout = client.layoutTreemap(
        [
          { groupIdx: 0, colorSlot: ChartColorSlot.Series0, label: 'Core' },
          { groupIdx: 1, colorSlot: ChartColorSlot.Series1, label: 'Modules' },
        ],
        [
          { groupIdx: 0, itemIdx: 0, weight: 60, colorSlot: ChartColorSlot.Series0, hatched: false, label: 'runtime', detail: '60 KB' },
          { groupIdx: 0, itemIdx: 1, weight: 30, colorSlot: ChartColorSlot.Series2, hatched: true, label: 'codec', detail: '30 KB' },
          { groupIdx: 1, itemIdx: 0, weight: 45, colorSlot: ChartColorSlot.Series1, hatched: false, label: 'charts', detail: '45 KB' },
        ],
        TreemapWeighting.Sqrt,
        640,
        360,
      );
      assert.equal(layout.groups.length, 2);
      assert.equal(layout.tiles.length, 3);

      const tmSpec: ChartSpec = {
        kind: ChartKind.Treemap,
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
        weighting: TreemapWeighting.Raw,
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
        xLabels: [],
        yLabels: [],
        series: [],
        referenceLines: [],
        treemapGroups: [
          {
            label: 'All',
            colorSlot: ChartColorSlot.Series0,
            items: [
              { label: 'Only', detail: '100%', weight: 100, colorSlot: ChartColorSlot.Series0, hatched: false },
            ],
          },
        ],
        heatmapCells: [],
      };
      const hit = client.hitTestChart(tmSpec, 400, 300, 200, 150);
      assert.deepEqual(hit, { groupIdx: 0, itemIdx: 0 });
      assert.equal(client.hitTestChart(tmSpec, 400, 300, -5, -5), null);

      const axis = client.computeNiceAxis(0, 84, AxisScale.Linear, AxisFormat.Percent, 5, null, null);
      assert.ok(axis.max >= 84 && axis.ticks.length >= 2);
      assert.equal(client.formatAxisValue(2048.0, AxisFormat.Bytes), '2KB');
      const idxs = client.selectXTickIndices(10, 200, 60);
      assert.equal(idxs[0], 0);
      assert.equal(idxs[idxs.length - 1], 9);
    }
  } finally {
    loaded.dispose();
  }
});
