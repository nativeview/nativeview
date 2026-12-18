import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import { ClipboardClient, type ClipboardProvider } from '../web/ts/clipboard_hybrid.generated.ts';
import { createClipboardHost } from '../web/js/host.js';

export * from '../web/ts/clipboard_hybrid.generated.ts';
/** The browser `ClipboardProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createClipboardHost };

/** Registers the browser `ClipboardProvider` as the default in-process provider for `new ClipboardClient()`. */
export function registerBrowserClipboardProvider(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): ClipboardProvider {
  const provider = createClipboardHost(undefined, rt) as unknown as ClipboardProvider;
  NvServiceRegistry.registerProvider(ClipboardClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `ClipboardClient` backed by `createClipboardHost` (zero FFI hop). */
export function createBrowserClipboardClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): ClipboardClient {
  return ClipboardClient.fromProvider(createClipboardHost(undefined, rt) as unknown as ClipboardProvider);
}

let _defaultClipboardHost: ClipboardProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(ClipboardClient.SERVICE_ID, () => {
  if (!_defaultClipboardHost) {
    _defaultClipboardHost = createClipboardHost(
      undefined,
      createHybridHostRuntime(),
    ) as unknown as ClipboardProvider;
  }
  return _defaultClipboardHost;
});
