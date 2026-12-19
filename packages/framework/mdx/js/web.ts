import * as _nv from '@nativeview/host';
import {
  MdxClient,
  MdxMethods,
  SearchIndexHandle,
  StreamParserHandle,
  decodeSearchDocInputWire,
  decodeStreamOptionsWire,
  encodeCompiledDocumentWire,
  encodeHighlightLineWire,
  encodeKeyValueWire,
  encodeSearchHitWire,
  encodeStreamUpdateWire,
  type MdxDirectWasmExports,
  type SearchDocInput,
} from './mdx_hybrid.generated.ts';

export * from './mdx_hybrid.generated.ts';

export interface LoadedMdxModule {
  readonly client: MdxClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

function readStreamHandle(r: _nv.WireReader): StreamParserHandle {
  const id = r.readU64();
  if (id === 0n) throw new _nv.WireCodecError('invalidHandle', 'zero StreamParserHandle on wire');
  return new StreamParserHandle(id);
}

function readSearchHandle(r: _nv.WireReader): SearchIndexHandle {
  const id = r.readU64();
  if (id === 0n) throw new _nv.WireCodecError('invalidHandle', 'zero SearchIndexHandle on wire');
  return new SearchIndexHandle(id);
}

/**
 * Loads the standalone `nativeview_mdx.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `MdxClient.SERVICE_ID` on a shared `WasmServiceRouter`.
 */
export async function loadMdxWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedMdxModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as MdxDirectWasmExports;
  const client = MdxClient.fromWasm(exports, host);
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
    unregister = router.register(MdxClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case MdxMethods.compileDocument: {
            const r = new _nv.WireReader(request);
            const route = r.readStr();
            const sourcePath = r.readStr();
            const src = r.readStr();
            r.requireEnd();
            const out = client.compileDocument(route, sourcePath, src);
            const w = new _nv.WireWriter();
            encodeCompiledDocumentWire(w, out);
            return w.toBytes();
          }
          case MdxMethods.parseFrontmatter: {
            const src = _nv.decodeUtf8Strict(request);
            const out = client.parseFrontmatter(src);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const kv of out) encodeKeyValueWire(w, kv);
            return w.toBytes();
          }
          case MdxMethods.highlightCode: {
            const r = new _nv.WireReader(request);
            const language = r.readStr();
            const code = r.readStr();
            r.requireEnd();
            const out = client.highlightCode(language, code);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const line of out) encodeHighlightLineWire(w, line);
            return w.toBytes();
          }
          case MdxMethods.isSafeUrl: {
            const url = _nv.decodeUtf8Strict(request);
            const out = client.isSafeUrl(url);
            const w = new _nv.WireWriter();
            w.putBool(out);
            return w.toBytes();
          }
          case MdxMethods.slugify: {
            const text = _nv.decodeUtf8Strict(request);
            return _nv.encodeUtf8Strict(client.slugify(text));
          }
          case MdxMethods.streamCreate: {
            const r = new _nv.WireReader(request);
            const opts = decodeStreamOptionsWire(r);
            r.requireEnd();
            const h = client.streamCreate(opts);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case MdxMethods.streamPushChunk: {
            const r = new _nv.WireReader(request);
            const h = readStreamHandle(r);
            const chunk = r.readStr();
            r.requireEnd();
            const out = client.streamPushChunk(h, chunk);
            const w = new _nv.WireWriter();
            encodeStreamUpdateWire(w, out);
            return w.toBytes();
          }
          case MdxMethods.streamFinish: {
            const r = new _nv.WireReader(request);
            const h = readStreamHandle(r);
            r.requireEnd();
            const out = client.streamFinish(h);
            const w = new _nv.WireWriter();
            encodeStreamUpdateWire(w, out);
            return w.toBytes();
          }
          case MdxMethods.streamDestroy: {
            const r = new _nv.WireReader(request);
            const h = readStreamHandle(r);
            r.requireEnd();
            client.streamDestroy(h);
            return new Uint8Array(0);
          }
          case MdxMethods.liveStreamCount: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const w = new _nv.WireWriter();
            w.putU32(client.liveStreamCount());
            return w.toBytes();
          }
          case MdxMethods.searchBuild: {
            const r = new _nv.WireReader(request);
            const n = r.readU32();
            if (n > _nv.MAX_WIRE_VEC_ITEMS) throw new _nv.WireCodecError('lenOverflow', String(n));
            const docs: Array<SearchDocInput> = [];
            for (let i = 0; i < n; i++) docs.push(decodeSearchDocInputWire(r));
            r.requireEnd();
            const h = client.searchBuild(docs);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case MdxMethods.searchEncode: {
            const r = new _nv.WireReader(request);
            const h = readSearchHandle(r);
            r.requireEnd();
            return client.searchEncode(h);
          }
          case MdxMethods.searchDecode: {
            const h = client.searchDecode(request);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case MdxMethods.searchQuery: {
            const r = new _nv.WireReader(request);
            const h = readSearchHandle(r);
            const text = r.readStr();
            const limit = r.readU32();
            r.requireEnd();
            const out = client.searchQuery(h, text, limit);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const hit of out) encodeSearchHitWire(w, hit);
            return w.toBytes();
          }
          case MdxMethods.searchDestroy: {
            const r = new _nv.WireReader(request);
            const h = readSearchHandle(r);
            r.requireEnd();
            client.searchDestroy(h);
            return new Uint8Array(0);
          }
          case MdxMethods.liveSearchCount: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const w = new _nv.WireWriter();
            w.putU32(client.liveSearchCount());
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown mdx method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
