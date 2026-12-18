import { createHybridHostRuntime, type HybridHostRuntime } from '@nativeview/host';
import { ClipboardClient, type HybridClipboardHost } from '../web/ts/clipboard_hybrid.generated.ts';
import { createClipboardHost } from '../web/js/host.js';

export * from '../web/ts/clipboard_hybrid.generated.ts';
/** The browser `HybridClipboardHost` the Rust web leaf installs; JS embedders can install it too. */
export { createClipboardHost };

/** Creates an in-process `ClipboardClient` backed by `createClipboardHost` (zero FFI hop). */
export function createBrowserClipboardClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): ClipboardClient {
  return ClipboardClient.fromHost(createClipboardHost(undefined, rt) as unknown as HybridClipboardHost);
}
