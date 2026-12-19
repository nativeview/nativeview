import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  RouterClient,
  RouterMethods,
  decodeRoutePatternWire,
  encodeRouteSnapshotWire,
} from '../../js/index.ts';

/**
 * Minimal local wire transport for standalone example execution.
 * In web/WASM apps, call `await loadRouterWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalRouterTransport implements NvServiceTransport {
  private stack: string[] = [];

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== RouterClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const r = new _nv.WireReader(request);
    const w = new _nv.WireWriter();
    switch (methodId) {
      case RouterMethods.createRouter: {
        const n = r.readU32();
        for (let i = 0; i < n; i += 1) decodeRoutePatternWire(r);
        this.stack = [r.readStr()];
        w.putU64(1n);
        return w.toBytes();
      }
      case RouterMethods.destroyRouter:
        return new Uint8Array(0);
      case RouterMethods.push: {
        r.readU64();
        const uri = r.readStr();
        this.stack.push(uri);
        encodeRouteSnapshotWire(w, {
          uri,
          patternName: 'issue',
          title: 'Issue',
          params: [{ key: 'id', value: '42' }],
          query: [],
          fragment: null,
          canGoBack: this.stack.length > 1,
          canGoForward: false,
          depth: this.stack.length,
          activeModalUri: null,
        });
        return w.toBytes();
      }
      case RouterMethods.pop: {
        if (this.stack.length > 1) this.stack.pop();
        encodeRouteSnapshotWire(w, {
          uri: this.stack[this.stack.length - 1] ?? '/',
          patternName: 'home',
          title: 'Home',
          params: [],
          query: [],
          fragment: null,
          canGoBack: this.stack.length > 1,
          canGoForward: true,
          depth: this.stack.length,
          activeModalUri: null,
        });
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalRouterTransport());

  // #region quickstart
  const router = new RouterClient();
  const handle = router.createRouter(
    [
      { name: 'home', pattern: '/', title: 'Home' },
      { name: 'issue', pattern: '/issues/:id', title: 'Issue' },
    ],
    '/',
  );
  try {
    const issue = router.push(handle, '/issues/42');
    if (issue.patternName !== 'issue' || !issue.canGoBack) {
      throw new Error('expected issue route');
    }

    const back = router.pop(handle);
    if (back.uri !== '/') {
      throw new Error('expected root route');
    }
  } finally {
    handle.close();
  }
  // #endregion quickstart

  console.log('TypeScript RouterClient example passed');
}

main();
