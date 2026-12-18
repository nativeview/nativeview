import { DirectError, ModStatus, NvServiceRegistry } from '@nativeview/host';
import { LinkingClient, type LinkingProvider } from '../../js/index.ts';

function main(): void {
  const opened: string[] = [];
  const pending: string[] = ['nvdemo://welcome'];
  const provider: LinkingProvider = {
    openUrl: (url) => { opened.push(url); },
    canOpenUrl: (url) => url.startsWith('https://') || url.startsWith('nvdemo://'),
    takePendingUrl: () => pending.shift() ?? null,
    isAppClip: () => false,
    presentAppClipOverlay: () => { throw new DirectError(ModStatus.Unsupported, 'not iOS'); },
    dismissAppClipOverlay: () => { throw new DirectError(ModStatus.Unsupported, 'not iOS'); },
  };
  // In a browser app, call `registerBrowserLinkingProvider()` at startup instead.
  NvServiceRegistry.registerProvider(LinkingClient.SERVICE_ID, provider);

  // #region quickstart
  const linking = new LinkingClient();

  const canOpen = linking.canOpenUrl('https://nativeview.dev/docs');
  linking.openUrl('https://nativeview.dev/docs');
  const initialUrl = linking.takePendingUrl();
  // #endregion quickstart

  if (!canOpen) throw new Error('expected https:// to be supported');
  if (initialUrl !== 'nvdemo://welcome') throw new Error(`unexpected initialUrl: ${String(initialUrl)}`);
  if (opened[0] !== 'https://nativeview.dev/docs') throw new Error('expected URL to be opened');
  console.log(`TypeScript LinkingClient example passed: ${initialUrl}`);
}

main();
