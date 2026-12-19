import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import { WebAuthClient, type WebAuthProvider } from '../web/ts/web_auth_hybrid.generated.ts';
import { createWebAuthHost } from '../web/js/host.js';

export * from '../web/ts/web_auth_hybrid.generated.ts';
/** The browser `WebAuthProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createWebAuthHost };

/** Registers the browser `WebAuthProvider` as the default in-process provider for `new WebAuthClient()`. */
export function registerBrowserWebAuthProvider(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): WebAuthProvider {
  const provider = createWebAuthHost(undefined, rt);
  NvServiceRegistry.registerProvider(WebAuthClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `WebAuthClient` backed by `createWebAuthHost` (zero FFI hop). */
export function createBrowserWebAuthClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): WebAuthClient {
  return WebAuthClient.fromProvider(createWebAuthHost(undefined, rt));
}

let _defaultWebAuthHost: WebAuthProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(WebAuthClient.SERVICE_ID, () => {
  if (!_defaultWebAuthHost) {
    _defaultWebAuthHost = createWebAuthHost(undefined, createHybridHostRuntime());
  }
  return _defaultWebAuthHost;
});
