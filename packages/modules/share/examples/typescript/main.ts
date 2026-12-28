import { NvServiceRegistry } from '@nativeview/host';
import {
  ShareClient,
  ShareOutcome,
  type ShareProvider,
} from '../../js/index.ts';

async function main(): Promise<void> {
  const provider: ShareProvider = {
    canShare: () => true,
    share: async () => ({ outcome: ShareOutcome.Completed, activityType: 'example.share' }),
  };
  // In a browser app, call `registerBrowserShareProvider()` at startup instead.
  NvServiceRegistry.registerProvider(ShareClient.SERVICE_ID, provider);

  // #region quickstart
  const share = new ShareClient();

  const available = share.canShare();
  const result = await share.share({
    title: 'NativeView Docs',
    text: 'Cross-platform native UI',
    url: 'https://nativeview.dev/docs',
    filePaths: [],
    attachment: null,
    subject: 'NativeView',
  });
  // #endregion quickstart

  if (!available) throw new Error('expected share to be available');
  if (result.outcome !== ShareOutcome.Completed) throw new Error('expected completed outcome');
  console.log(`TypeScript ShareClient example passed: ${result.activityType}`);
}

await main();
