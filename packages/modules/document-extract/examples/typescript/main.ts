import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  DocumentExtractClient,
  DocumentExtractMethods,
  DocumentKind,
  decodeExtractOptionsWire,
  encodeExtractedDocumentWire,
  type ExtractOptions,
} from '../../js/index.ts';

/**
 * Minimal wire `NvServiceTransport` for standalone execution.
 * In web/WASM apps, call `await loadDocumentExtractWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalDocumentExtractTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== DocumentExtractClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === DocumentExtractMethods.detectKind) {
      const r = new _nv.WireReader(request);
      const name = r.readStr();
      r.readBytes();
      r.requireEnd();
      w.putU32(name.endsWith('.html') ? DocumentKind.Html : DocumentKind.PlainText);
      return w.toBytes();
    }
    if (methodId === DocumentExtractMethods.detectMime) {
      return new TextEncoder().encode('text/html');
    }
    if (methodId === DocumentExtractMethods.extractBytes) {
      const r = new _nv.WireReader(request);
      const name = r.readStr();
      r.readBytes();
      decodeExtractOptionsWire(r);
      r.requireEnd();
      encodeExtractedDocumentWire(w, {
        name,
        kind: DocumentKind.Html,
        mime: 'text/html',
        text: 'Lease Notice\nRent: 1,500 € & utilities.',
        pageCount: null,
        usedOcr: false,
        truncated: false,
        warnings: [],
      });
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalDocumentExtractTransport());
  // #region quickstart
  const extractor = new DocumentExtractClient();
  const html = new TextEncoder().encode(
    '<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>',
  );

  const kind = extractor.detectKind('notice.html', html);
  if (kind !== DocumentKind.Html) {
    throw new Error('expected Html document kind');
  }
  if (extractor.detectMime(kind, 'notice.html', html) !== 'text/html') {
    throw new Error('expected text/html MIME type');
  }

  const opts: ExtractOptions = {
    maxFileBytes: 32n * 1024n * 1024n,
    maxOutputChars: 500_000,
    ocrLanguages: ['en-US'],
    enableOcr: false,
  };
  const doc = extractor.extractBytes('notice.html', html, opts);
  if (!doc.text.includes('1,500 € & utilities.') || doc.truncated) {
    throw new Error('expected extracted HTML text');
  }
  // #endregion quickstart
  console.log(`TypeScript DocumentExtractClient example passed: ${doc.mime}`);
}

main();
