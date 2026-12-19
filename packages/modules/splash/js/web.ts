import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import { createSplashHost } from '../web/js/host.js';
import { SplashClient, type SplashProvider } from '../web/ts/splash_hybrid.generated.ts';

export * from '../web/ts/splash_hybrid.generated.ts';
/** The browser `SplashProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createSplashHost };

/** Registers the browser DOM splash provider as the default `SplashClient()` provider. */
export function registerBrowserSplashProvider(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): SplashProvider {
  const provider = createSplashHost(undefined, rt) as SplashProvider;
  NvServiceRegistry.registerProvider(SplashClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process browser `SplashClient` backed by the `#nv-splash` DOM host. */
export function createBrowserSplashClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): SplashClient {
  return SplashClient.fromProvider(createSplashHost(undefined, rt) as SplashProvider);
}

let _defaultSplashHost: SplashProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(SplashClient.SERVICE_ID, () => {
  if (!_defaultSplashHost) {
    _defaultSplashHost = createSplashHost(undefined, createHybridHostRuntime()) as SplashProvider;
  }
  return _defaultSplashHost;
});
