import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  IconsClient,
  IconsMethods,
  encodeIconPackInfoWire,
  encodeResolvedIconDataWire,
} from '../../js/index.ts';

/**
 * Minimal wire `NvServiceTransport` for standalone execution.
 * In web/WASM apps, call `await loadIconsWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalIconsTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== IconsClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    switch (methodId) {
      case IconsMethods.createRegistry:
        w.putU64(1n);
        return w.toBytes();
      case IconsMethods.destroyRegistry:
        return new Uint8Array(0);
      case IconsMethods.buildPack:
        return new Uint8Array([0x4e, 0x56, 0x49, 0x50]);
      case IconsMethods.mountPack:
        encodeIconPackInfoWire(w, {
          prefix: 'lucide',
          licenseSpdx: 'ISC',
          author: 'Lucide',
          version: '0.460.0',
          iconCount: 2,
          hasNames: true,
        });
        return w.toBytes();
      case IconsMethods.resolve:
        w.putBool(true);
        encodeResolvedIconDataWire(w, {
          fullId: 'lucide:arrow-right',
          width: 24,
          height: 24,
          flags: 1,
          mirrorRtl: true,
          multicolor: false,
          svgWords: [1, 2],
          inlineSvg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"></svg>',
        });
        return w.toBytes();
      case IconsMethods.suggest:
        w.putU32(1);
        w.putStr('search');
        return w.toBytes();
      case IconsMethods.isDirectionalName: {
        const name = _nv.decodeUtf8Strict(request);
        w.putBool(name.endsWith('-right') || name.endsWith('-left'));
        return w.toBytes();
      }
      default:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalIconsTransport());
  // #region quickstart
  const icons = new IconsClient();

  const pack = icons.buildPack({
    prefix: 'lucide',
    licenseSpdx: 'ISC',
    author: 'Lucide',
    version: '0.460.0',
    includeNames: true,
    icons: [
      {
        name: 'arrow-right',
        svgMarkup: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 12h14"/></svg>',
        flags: 1,
      },
    ],
  });

  const registry = icons.createRegistry();
  try {
    const mounted = icons.mountPack(registry, pack);
    if (mounted.prefix !== 'lucide') throw new Error('expected lucide prefix');

    const resolved = icons.resolve(registry, 'lucide:arrow-right', 24, 24, 0x38bdf8ff);
    if (!resolved || !resolved.mirrorRtl) throw new Error('expected RTL arrow-right icon');

    const suggestions = icons.suggest(registry, 'lucide', 'serch', 3);
    if (suggestions.length === 0 || !icons.isDirectionalName('arrow-right')) {
      throw new Error('expected suggestions and directional heuristic');
    }
  } finally {
    registry.close();
  }
  // #endregion quickstart
  console.log('TypeScript IconsClient example passed');
}

main();
