import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import { ShareClient, type ShareProvider } from '../web/ts/share_hybrid.generated.ts';
import { createShareHost } from '../web/js/host.js';

export * from '../web/ts/share_hybrid.generated.ts';
/** The browser `ShareProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createShareHost };

/** Registers the browser `ShareProvider` as the default in-process provider for `new ShareClient()`. */
export function registerBrowserShareProvider(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): ShareProvider {
  const provider = createShareHost(undefined, rt);
  NvServiceRegistry.registerProvider(ShareClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `ShareClient` backed by `createShareHost` (zero FFI hop). */
export function createBrowserShareClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): ShareClient {
  return ShareClient.fromProvider(createShareHost(undefined, rt));
}

let _defaultShareHost: ShareProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(ShareClient.SERVICE_ID, () => {
  if (!_defaultShareHost) {
    _defaultShareHost = createShareHost(undefined, createHybridHostRuntime());
  }
  return _defaultShareHost;
});
