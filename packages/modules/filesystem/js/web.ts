import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import { FilesystemClient, type FilesystemProvider } from '../web/ts/filesystem_hybrid.generated.ts';
import { createFilesystemHost } from '../web/js/host.js';

export * from '../web/ts/filesystem_hybrid.generated.ts';
/** The browser `FilesystemProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createFilesystemHost };

/** Registers the browser `FilesystemProvider` as the default in-process provider for `new FilesystemClient()`. */
export function registerBrowserFilesystemProvider(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): FilesystemProvider {
  const provider = createFilesystemHost(undefined, rt);
  NvServiceRegistry.registerProvider(FilesystemClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `FilesystemClient` backed by `createFilesystemHost` (zero FFI hop). */
export function createBrowserFilesystemClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): FilesystemClient {
  return FilesystemClient.fromProvider(createFilesystemHost(undefined, rt));
}

let _defaultFilesystemHost: FilesystemProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(FilesystemClient.SERVICE_ID, () => {
  if (!_defaultFilesystemHost) {
    _defaultFilesystemHost = createFilesystemHost(undefined, createHybridHostRuntime());
  }
  return _defaultFilesystemHost;
});
