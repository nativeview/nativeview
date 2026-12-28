import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  AxisFormat,
  AxisScale,
  ChartColorSlot,
  ChartKind,
  ChartSeriesKind,
  ChartTheme,
  ChartYAxis,
  ChartsClient,
  ChartsMethods,
  TreemapWeighting,
  decodeChartSpecWire,
  decodeTreemapGroupInputWire,
  decodeTreemapTileInputWire,
  encodeTreemapLayoutWire,
  type ChartSpec,
} from '../../js/index.ts';

class LocalChartsTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== ChartsClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === ChartsMethods.renderStandaloneSvgThemed) {
      const r = new _nv.WireReader(request);
      const spec = decodeChartSpecWire(r);
      r.readU32();
      r.readF32();
      r.readF32();
      r.requireEnd();
      const title = spec.series[0]?.name ?? 'Chart';
      return _nv.encodeUtf8Strict(`<svg xmlns="http://www.w3.org/2000/svg"><text>${title}</text></svg>`);
    }
    if (methodId === ChartsMethods.layoutTreemap) {
      const r = new _nv.WireReader(request);
      const gn = r.readU32();
      const groups = [];
      for (let i = 0; i < gn; i++) groups.push(decodeTreemapGroupInputWire(r));
      const tn = r.readU32();
      const tiles = [];
      for (let i = 0; i < tn; i++) tiles.push(decodeTreemapTileInputWire(r));
      r.readU32();
      r.readF32();
      r.readF32();
      r.requireEnd();
      encodeTreemapLayoutWire(w, {
        groups: groups.map((g) => ({
          groupIdx: g.groupIdx,
          rect: { x: 0, y: 0, w: 1, h: 1 },
          headerRect: { x: 0, y: 0, w: 1, h: 0.1 },
          contentRect: { x: 0, y: 0.1, w: 1, h: 0.9 },
          colorSlot: g.colorSlot,
          showHeader: true,
          tileStart: 0,
          tileEnd: tiles.length,
        })),
        tiles: tiles.map((t) => ({
          groupIdx: t.groupIdx,
          itemIdx: t.itemIdx,
          rect: { x: 0, y: 0.1, w: 0.5, h: 0.9 },
          colorSlot: t.colorSlot,
          hatched: t.hatched,
          showLabel: true,
          showDetail: true,
        })),
      });
      return w.toBytes();
    }
    if (methodId === ChartsMethods.formatAxisValue) {
      const r = new _nv.WireReader(request);
      r.readF64();
      r.readU32();
      r.requireEnd();
      return _nv.encodeUtf8Strict('2KB');
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalChartsTransport());

  // #region quickstart
  const charts = new ChartsClient();

  const spec: ChartSpec = {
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
    xTitle: '',
    yTitle: '',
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
    referenceLines: [],
    treemapGroups: [],
    heatmapCells: [],
  };

  const svg = charts.renderStandaloneSvgThemed(spec, ChartTheme.Dark, 640, 320);
  if (!svg.startsWith('<svg ') || !svg.includes('Revenue')) {
    throw new Error('unexpected standalone SVG output');
  }

  const treemap = charts.layoutTreemap(
    [{ groupIdx: 0, colorSlot: ChartColorSlot.Series0, label: 'Core' }],
    [{ groupIdx: 0, itemIdx: 0, weight: 60, colorSlot: ChartColorSlot.Series0, hatched: false, label: 'runtime', detail: '60 KB' }],
    TreemapWeighting.Sqrt,
    640,
    360,
  );
  if (treemap.tiles.length !== 1) throw new Error('expected 1 treemap tile');

  const label = charts.formatAxisValue(2048.0, AxisFormat.Bytes);
  if (label !== '2KB') throw new Error(`unexpected axis label: ${label}`);
  // #endregion quickstart

  console.log(`TypeScript ChartsClient example passed (${svg.length} B SVG)`);
}

main();
