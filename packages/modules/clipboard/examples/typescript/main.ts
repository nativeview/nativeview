import {
  ClipboardClient,
  ClipboardFormat,
  registerBrowserClipboardProvider,
} from '../../js/index.ts';

/** Demonstrates calling `ClipboardClient` from TypeScript in-process (zero FFI hop). */
async function main(): Promise<void> {
  registerBrowserClipboardProvider();

  // #region quickstart
  const clipboard = new ClipboardClient();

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
