/**
 * Shared Web/WASM service router implementing `NvServiceTransport`.
 *
 * Mirrors native `libnv_runtime`'s dynamic host-ops router on the web: one shared `@nativeview/host`
 * runtime owns the wire codec, `DirectWasmHost` plumbing, and this router, while each per-module
 * `.wasm` (`nativeview_storage.wasm`, `nativeview_http.wasm`, ...) registers its `serviceId` on the
 * router at load time without duplicating runtime or transport code.
 */
import { DirectError, ModStatus } from './direct_hybrid.ts';
import type { DirectCallOptions } from './direct_wasm.ts';
import { NvServiceRegistry } from './service_registry.ts';
import type { NvRawHostEvent, NvServiceTransport } from './service_transport.ts';

/** Raw wire-frame handler registered by a loaded per-module `.wasm` (or JS adapter). */
export interface WasmServiceHandler {
  invokeSync?(methodId: number, request: Uint8Array): Uint8Array;
  invokeAsync?(methodId: number, request: Uint8Array, options?: DirectCallOptions): Promise<Uint8Array>;
  events?(signal?: AbortSignal): AsyncIterable<NvRawHostEvent>;
  dispose?(): void;
}

/** Accepted input types for loading a per-module `.wasm` binary in Node or Browser. */
export type WasmModuleSource =
  | WebAssembly.Module
  | BufferSource
  | Response
  | Promise<Response>;

/**
 * Instantiates a per-module `.wasm` using `WebAssembly.instantiateStreaming` when given a
 * browser `Response` (falling back to `arrayBuffer()` when MIME types differ) or direct
 * `WebAssembly.instantiate` for `BufferSource` / `WebAssembly.Module`.
 */
export async function instantiateWasmModule(
  source: WasmModuleSource,
  imports: WebAssembly.Imports,
): Promise<WebAssembly.Instance> {
  if (source instanceof WebAssembly.Module) {
    return WebAssembly.instantiate(source, imports);
  }
  const resolved = source instanceof Promise ? await source : source;
  if (typeof Response !== 'undefined' && resolved instanceof Response) {
    if (typeof WebAssembly.instantiateStreaming === 'function') {
      try {
        const cloned = resolved.clone();
        const { instance } = await WebAssembly.instantiateStreaming(cloned, imports);
        return instance;
      } catch {
        // Fall through to `arrayBuffer()` when dev servers omit `application/wasm`.
      }
    }
    const bytes = await resolved.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(bytes, imports);
    return instance;
  }
  const { instance } = await WebAssembly.instantiate(resolved as BufferSource, imports);
  return instance;
}

/** Most bytes one call of `crypto.getRandomValues` may ask for. */
const MAX_RANDOM_CHUNK = 65_536;

/**
 * Fills `len` bytes of `memory` at `ptr` with random numbers from the browser or Node, as a module
 * import. Returns `0`, or `-1` when there is no memory yet or no source of random numbers.
 */
export function fillWasmRandom(
  memory: WebAssembly.Memory | null,
  ptr: number,
  len: number,
): number {
  const source = globalThis.crypto;
  if (!memory || typeof source?.getRandomValues !== 'function') return -1;
  const view = new Uint8Array(memory.buffer, ptr >>> 0, len >>> 0);
  for (let at = 0; at < view.length; at += MAX_RANDOM_CHUNK) {
    source.getRandomValues(view.subarray(at, at + MAX_RANDOM_CHUNK));
  }
  return 0;
}

/**
 * Single shared Web/WASM `NvServiceTransport` onto which per-module `.wasm` libraries register
 * their services at load time.
 */
export class WasmServiceRouter implements NvServiceTransport {
  private readonly handlers = new Map<number, WasmServiceHandler>();

  /** Registers (or replaces) the handler for `serviceId`, disposing any replaced handler. */
  register(serviceId: number, handler: WasmServiceHandler): () => void {
    const prev = this.handlers.get(serviceId);
    if (prev && prev !== handler) {
      prev.dispose?.();
    }
    this.handlers.set(serviceId, handler);
    return () => {
      if (this.handlers.get(serviceId) === handler) {
        this.handlers.delete(serviceId);
        handler.dispose?.();
      }
    };
  }

  /** Returns true when a module has registered for `serviceId`. */
  has(serviceId: number): boolean {
    return this.handlers.has(serviceId);
  }

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    const h = this.handlers.get(serviceId);
    if (!h || !h.invokeSync) {
      throw new DirectError(ModStatus.Unsupported, `no sync WASM module registered for service ${serviceId}`);
    }
    return h.invokeSync(methodId, request);
  }

  invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: DirectCallOptions,
  ): Promise<Uint8Array> {
    const h = this.handlers.get(serviceId);
    if (!h) {
      return Promise.reject(
        new DirectError(ModStatus.Unsupported, `no WASM module registered for service ${serviceId}`),
      );
    }
    if (h.invokeAsync) {
      return h.invokeAsync(methodId, request, options);
    }
    if (h.invokeSync) {
      try {
        return Promise.resolve(h.invokeSync(methodId, request));
      } catch (err) {
        return Promise.reject(err);
      }
    }
    return Promise.reject(
      new DirectError(ModStatus.Unsupported, `WASM service ${serviceId} has no invoke handler`),
    );
  }

  async *events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    const h = this.handlers.get(serviceId);
    if (h?.events) {
      yield* h.events(signal);
    }
  }

  /** Disposes and unregisters every loaded WASM module attached to this router. */
  disposeAll(): void {
    const all = Array.from(this.handlers.values());
    this.handlers.clear();
    for (const h of all) {
      h.dispose?.();
    }
  }
}

let _defaultWasmRouter: WasmServiceRouter | null = null;

/**
 * Returns the shared default `WasmServiceRouter` and ensures it is installed on
 * `NvServiceRegistry.defaultTransport()` when no other default transport is active.
 */
export function getDefaultWasmRouter(): WasmServiceRouter {
  if (!_defaultWasmRouter) {
    _defaultWasmRouter = new WasmServiceRouter();
  }
  if (!NvServiceRegistry.defaultTransport()) {
    NvServiceRegistry.setDefaultTransport(_defaultWasmRouter);
  }
  return _defaultWasmRouter;
}
