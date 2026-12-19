import { NvServiceRegistry, createHybridHostRuntime } from '@nativeview/host';
import { AiClient, type AiProvider } from '../web/ts/ai_hybrid.generated.ts';
import { WebAiHost } from '../web/js/host.js';

export * from '../web/ts/ai_hybrid.generated.ts';
export { WebAiHost } from '../web/js/host.js';

let _defaultAiHost: AiProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(AiClient.SERVICE_ID, () => {
  if (!_defaultAiHost) {
    _defaultAiHost = new WebAiHost(undefined, createHybridHostRuntime()) as unknown as AiProvider;
  }
  return _defaultAiHost;
});
