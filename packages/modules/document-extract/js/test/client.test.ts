import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  DocumentExtractClient,
  DocumentExtractMethods,
  DocumentKind,
  loadDocumentExtractWasm,
  type ExtractOptions,
} from '../index.ts';

function defaultOpts(): ExtractOptions {
  return {
    maxFileBytes: 32n * 1024n * 1024n,
    maxOutputChars: 500_000,
    ocrLanguages: ['en-US'],
    enableOcr: false,
  };
}

test('DocumentExtractClient.fromWasm + WasmServiceRouter execute live Rust engine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_DOCUMENT_EXTRACT_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_document_extract.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build document-extract --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadDocumentExtractWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = DocumentExtractClient.fromTransport(router);
  const enc = new TextEncoder();
  const html = enc.encode('<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>');

  try {
    for (const client of [direct, routed]) {
      const kind = client.detectKind('notice.html', html);
      assert.equal(kind, DocumentKind.Html);
      assert.equal(client.detectMime(kind, 'notice.html', html), 'text/html');
      assert.equal(client.detectKind('upload.bin', enc.encode('%PDF-1.7\n')), DocumentKind.Pdf);

      const doc = client.extractBytes('notice.html', html, defaultOpts());
      assert.equal(doc.kind, DocumentKind.Html);
      assert.equal(doc.mime, 'text/html');
      assert.ok(doc.text.includes('1,500 € & utilities.'));
      assert.equal(doc.truncated, false);

      assert.throws(() => {
        client.extractBytes('notice.html', html, {
          ...defaultOpts(),
          maxFileBytes: 8n,
        });
      });

      const asyncDoc = await client.extractBytesAsync('notice.html', html, defaultOpts());
      assert.equal(asyncDoc.text, doc.text);
      assert.equal(asyncDoc.kind, DocumentKind.Html);

      // wasm32 has no local filesystem: extractFileAsync returns Unsupported.
      await assert.rejects(
        () => client.extractFileAsync('/tmp/does-not-exist.md', defaultOpts()),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Unsupported,
      );
    }

    assert.throws(() => {
      router.invokeSync(
        DocumentExtractClient.SERVICE_ID,
        DocumentExtractMethods.detectKind,
        new Uint8Array([0xff, 0xff]),
      );
    });
    assert.throws(() => {
      router.invokeSync(DocumentExtractClient.SERVICE_ID, 9999, new Uint8Array(0));
    });
  } finally {
    loaded.dispose();
  }
});
