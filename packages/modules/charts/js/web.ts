import * as _nv from '@nativeview/host';
import {
  ChartsClient,
  ChartsMethods,
  decodeAxisFormatWire,
  decodeAxisScaleWire,
  decodeChartPaletteWire,
  decodeChartSpecWire,
  decodeChartThemeWire,
  decodeTreemapGroupInputWire,
  decodeTreemapTileInputWire,
  decodeTreemapWeightingWire,
  decodeWebSvgOptionsWire,
  encodeAxisLayoutWire,
  encodeChartPaletteWire,
  encodeChartSelectionWire,
  encodeTileLabelVisibilityWire,
  encodeTreemapLayoutWire,
  type ChartsDirectWasmExports,
} from '../web/ts/charts_hybrid.generated.ts';

export * from '../web/ts/charts_hybrid.generated.ts';

export interface LoadedChartsModule {
  readonly client: ChartsClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Instantiates the standalone `nativeview_charts.wasm` Direct-FFI module and returns a ready
 * `ChartsClient` (optionally registering it on `router` so `ChartsClient.fromTransport(router)`
 * dispatches directly to it).
 */
export async function loadChartsWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedChartsModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as ChartsDirectWasmExports;
  const client = ChartsClient.fromWasm(exports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;
  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(ChartsClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case ChartsMethods.defaultPalette: {
            const r = new _nv.WireReader(request);
            const theme = decodeChartThemeWire(r);
            r.requireEnd();
            const out = client.defaultPalette(theme);
            const w = new _nv.WireWriter();
            encodeChartPaletteWire(w, out);
            return w.toBytes();
          }
          case ChartsMethods.tileLabelVisibility: {
            const r = new _nv.WireReader(request);
            const pxW = r.readF32();
            const pxH = r.readF32();
            const hasDetail = r.readBool();
            r.requireEnd();
            const out = client.tileLabelVisibility(pxW, pxH, hasDetail);
            const w = new _nv.WireWriter();
            encodeTileLabelVisibilityWire(w, out);
            return w.toBytes();
          }
          case ChartsMethods.renderStandaloneSvg: {
            const r = new _nv.WireReader(request);
            const spec = decodeChartSpecWire(r);
            const palette = decodeChartPaletteWire(r);
            const width = r.readF32();
            const height = r.readF32();
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.renderStandaloneSvg(spec, palette, width, height));
          }
          case ChartsMethods.renderStandaloneSvgThemed: {
            const r = new _nv.WireReader(request);
            const spec = decodeChartSpecWire(r);
            const theme = decodeChartThemeWire(r);
            const width = r.readF32();
            const height = r.readF32();
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.renderStandaloneSvgThemed(spec, theme, width, height));
          }
          case ChartsMethods.renderWebSvg: {
            const r = new _nv.WireReader(request);
            const spec = decodeChartSpecWire(r);
            const title = r.readStr();
            const ariaLabel = r.readStr();
            const width = r.readF32();
            const height = r.readF32();
            const options = decodeWebSvgOptionsWire(r);
            r.requireEnd();
            return _nv.encodeUtf8Strict(
              client.renderWebSvg(spec, title, ariaLabel, width, height, options),
            );
          }
          case ChartsMethods.layoutTreemap: {
            const r = new _nv.WireReader(request);
            const gn = r.readU32();
            const groups = [];
            for (let i = 0; i < gn; i++) groups.push(decodeTreemapGroupInputWire(r));
            const tn = r.readU32();
            const items = [];
            for (let i = 0; i < tn; i++) items.push(decodeTreemapTileInputWire(r));
            const weighting = decodeTreemapWeightingWire(r);
            const refWidth = r.readF32();
            const refHeight = r.readF32();
            r.requireEnd();
            const out = client.layoutTreemap(groups, items, weighting, refWidth, refHeight);
            const w = new _nv.WireWriter();
            encodeTreemapLayoutWire(w, out);
            return w.toBytes();
          }
          case ChartsMethods.hitTestChart: {
            const r = new _nv.WireReader(request);
            const spec = decodeChartSpecWire(r);
            const width = r.readF32();
            const height = r.readF32();
            const x = r.readF32();
            const y = r.readF32();
            r.requireEnd();
            const out = client.hitTestChart(spec, width, height, x, y);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeChartSelectionWire(w, out);
            }
            return w.toBytes();
          }
          case ChartsMethods.computeNiceAxis: {
            const r = new _nv.WireReader(request);
            const dataMin = r.readF32();
            const dataMax = r.readF32();
            const scale = decodeAxisScaleWire(r);
            const format = decodeAxisFormatWire(r);
            const maxTicks = r.readU32();
            const forcedMin = r.readBool() ? r.readF32() : null;
            const forcedMax = r.readBool() ? r.readF32() : null;
            r.requireEnd();
            const out = client.computeNiceAxis(
              dataMin,
              dataMax,
              scale,
              format,
              maxTicks,
              forcedMin,
              forcedMax,
            );
            const w = new _nv.WireWriter();
            encodeAxisLayoutWire(w, out);
            return w.toBytes();
          }
          case ChartsMethods.formatAxisValue: {
            const r = new _nv.WireReader(request);
            const value = r.readF64();
            const format = decodeAxisFormatWire(r);
            r.requireEnd();
            return _nv.encodeUtf8Strict(client.formatAxisValue(value, format));
          }
          case ChartsMethods.selectXTickIndices: {
            const r = new _nv.WireReader(request);
            const count = r.readU32();
            const availableWidth = r.readF32();
            const minSlotPx = r.readF32();
            r.requireEnd();
            const out = client.selectXTickIndices(count, availableWidth, minSlotPx);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const idx of out) w.putU32(idx);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown charts method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(ChartsClient.SERVICE_ID, () => {
  _nv.tryAutoLoadNativeModule('nativeview_charts', {
    envVar: 'NV_CHARTS_DYLIB',
    moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_charts_reregister_runtime',
    unregisterSymbol: 'nv_mod_charts_unregister_runtime',
  });
});
