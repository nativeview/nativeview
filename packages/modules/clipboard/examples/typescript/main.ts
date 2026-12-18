import * as _nv from '@nativeview/host';
import {
  ClipboardClient,
  ClipboardFormat,
  createClipboardHost,
  type HybridClipboardHost,
} from '../../js/index.ts';

/** Demonstrates calling `ClipboardClient` from TypeScript in-process (zero FFI hop). */
async function main(): Promise<void> {
  const host = createClipboardHost(undefined, {
    ..._nv.ModStatus,
    fail(code: _nv.ModStatus, message: string): _nv.HostError {
      return Object.assign(new Error(message), { code });
    },
    fromDomError(err: unknown, fallback: _nv.ModStatus): _nv.HostError {
      return Object.assign(new Error(String(err)), { code: fallback });
    },
    utf8ByteLen: _nv.utf8ByteLen,
    ownedSession: _nv.ownedSession,
  }) as unknown as HybridClipboardHost;

  // #region quickstart
  const clipboard = ClipboardClient.fromHost(host);

  clipboard.writeText('Hello from TypeScript');
  const hasText = clipboard.hasText();
  const text = clipboard.readText();

  clipboard.writeRich({
    plainText: 'Native View',
    html: '<strong>Native View</strong>',
    rtf: null,
  });
  const hasHtml = clipboard.hasFormat(ClipboardFormat.Html);
  // #endregion quickstart

  if (!hasText) throw new Error('expected clipboard text');
  if (text !== 'Hello from TypeScript') {
    throw new Error(`unexpected clipboard text: ${String(text)}`);
  }
  if (!hasHtml) throw new Error('expected HTML format');
  clipboard.clear();
  console.log(`TypeScript ClipboardClient example passed: ${text}`);
}

await main();
