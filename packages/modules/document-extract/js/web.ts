import * as _nv from '@nativeview/host';
import {
  DocumentExtractClient,
  DocumentExtractMethods,
  decodeDocumentKindWire,
  decodeExtractOptionsWire,
  encodeExtractedDocumentWire,
  type DocumentExtractDirectWasmExports,
} from './document_extract_hybrid.generated.ts';

export * from './document_extract_hybrid.generated.ts';

export interface LoadedDocumentExtractModule {
  readonly client: DocumentExtractClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_document_extract.wasm` module against `@nativeview/host`'s
 * shared `DirectWasmHost` and optionally registers `DocumentExtractClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `DocumentExtractClient.fromTransport(router)` and
 * `DocumentExtractClient.fromWasm(...)` share the same WASM instance without duplicating runtime
 * or codec code.
 */
export async function loadDocumentExtractWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedDocumentExtractModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as DocumentExtractDirectWasmExports;
  const client = DocumentExtractClient.fromWasm(exports, host);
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
    unregister = router.register(DocumentExtractClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case DocumentExtractMethods.detectKind: {
            const r = new _nv.WireReader(request);
            const name = r.readStr();
            const bytes = r.readBytes();
            r.requireEnd();
            const out = client.detectKind(name, bytes);
            const w = new _nv.WireWriter();
            w.putU32(out);
            return w.toBytes();
          }
          case DocumentExtractMethods.detectMime: {
            const r = new _nv.WireReader(request);
            const kind = decodeDocumentKindWire(r);
            const name = r.readStr();
            const bytes = r.readBytes();
            r.requireEnd();
            const out = client.detectMime(kind, name, bytes);
            return new TextEncoder().encode(out);
          }
          case DocumentExtractMethods.extractBytes: {
            const r = new _nv.WireReader(request);
            const name = r.readStr();
            const bytes = r.readBytes();
            const opts = decodeExtractOptionsWire(r);
            r.requireEnd();
            const out = client.extractBytes(name, bytes, opts);
            const w = new _nv.WireWriter();
            encodeExtractedDocumentWire(w, out);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(
              _nv.ModStatus.Unsupported,
              `unknown sync document-extract method ${methodId}`,
            );
        }
      },
      async invokeAsync(
        methodId: number,
        request: Uint8Array,
        options?: _nv.DirectCallOptions,
      ): Promise<Uint8Array> {
        switch (methodId) {
          case DocumentExtractMethods.extractBytesAsync: {
            const r = new _nv.WireReader(request);
            const name = r.readStr();
            const bytes = r.readBytes();
            const opts = decodeExtractOptionsWire(r);
            r.requireEnd();
            const out = await client.extractBytesAsync(name, bytes, opts, options);
            const w = new _nv.WireWriter();
            encodeExtractedDocumentWire(w, out);
            return w.toBytes();
          }
          case DocumentExtractMethods.extractFileAsync: {
            const r = new _nv.WireReader(request);
            const path = r.readStr();
            const opts = decodeExtractOptionsWire(r);
            r.requireEnd();
            const out = await client.extractFileAsync(path, opts, options);
            const w = new _nv.WireWriter();
            encodeExtractedDocumentWire(w, out);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(
              _nv.ModStatus.Unsupported,
              `unknown async document-extract method ${methodId}`,
            );
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
