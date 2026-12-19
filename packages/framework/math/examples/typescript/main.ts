import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  MathClient,
  MathDisplayMode,
  MathMethods,
  decodeMathSvgConfigWire,
  encodeRenderedMathSvgWire,
  type MathSvgConfig,
} from '../../js/index.ts';

/**
 * Minimal wire `NvServiceTransport` for standalone execution.
 * In web/WASM apps, call `await loadMathWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalMathTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== MathClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === MathMethods.texToSvg) {
      const r = new _nv.WireReader(request);
      r.readStr();
      const cfg = decodeMathSvgConfigWire(r);
      r.requireEnd();
      encodeRenderedMathSvgWire(w, {
        svg: '<svg xmlns="http://www.w3.org/2000/svg"><title>quadratic</title></svg>',
        width: cfg.fontSize * 6 + cfg.padding * 2,
        height: cfg.fontSize * 2 + cfg.padding * 2,
        baseline: cfg.fontSize * 1.2 + cfg.padding,
        spoken: 'x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a',
        diagnostics: [],
      });
      return w.toBytes();
    }
    if (methodId === MathMethods.texToSpokenText) {
      return new TextEncoder().encode(
        'x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a',
      );
    }
    if (methodId === MathMethods.validateTex) {
      w.putLen(0);
      return w.toBytes();
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalMathTransport());
  // #region quickstart
  const math = new MathClient();

  const tex = String.raw`x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}`;
  const diagnostics = math.validateTex(tex);
  if (diagnostics.length !== 0) {
    throw new Error('expected valid LaTeX expression');
  }

  const config: MathSvgConfig = {
    display: MathDisplayMode.Display,
    fontSize: 20.0,
    color: '#1e293b',
    padding: 4.0,
  };
  const rendered = math.texToSvg(tex, config);
  if (!rendered.svg.startsWith('<svg ') || rendered.width <= 0 || rendered.height <= 0) {
    throw new Error('expected non-empty rendered SVG');
  }

  const spoken = math.texToSpokenText(tex);
  if (!spoken.includes('square root of')) {
    throw new Error('expected spoken math description');
  }
  // #endregion quickstart
  console.log(`TypeScript MathClient example passed: ${rendered.width}x${rendered.height}`);
}

main();
