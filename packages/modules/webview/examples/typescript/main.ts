import * as _nv from '@nativeview/host';
import {
  createWebViewHost,
  WebViewClient,
  type HybridWebViewEvents,
} from '../../js/index.ts';

const noopEvents: HybridWebViewEvents = {
  loadStart: () => _nv.ModStatus.Ok,
  loadEnd: () => _nv.ModStatus.Ok,
  error: () => _nv.ModStatus.Ok,
  message: () => _nv.ModStatus.Ok,
};

function main(): void {
  const host = createWebViewHost(noopEvents, {
    ..._nv.ModStatus,
    fail: (code, msg) => Object.assign(new Error(msg), { code }),
    fromDomError: (err, fallback) => Object.assign(new Error(String(err)), { code: fallback }),
    utf8ByteLen: _nv.utf8ByteLen,
    ownedSession: _nv.ownedSession,
  });
  _nv.NvServiceRegistry.registerProvider(WebViewClient.SERVICE_ID, host);

  // #region quickstart
  const webview = new WebViewClient();
  const sid = webview.createSession({
    initialUrl: 'https://example.com/',
    allowsBackForward: true,
    javascriptEnabled: true,
    userAgent: null,
    dataPartition: null,
    ephemeral: false,
  });
  webview.navigate(sid, 'https://example.com/docs');
  const url = webview.currentUrl(sid);
  webview.closeSession(sid);
  // #endregion quickstart

  host.dispose?.();
  if (url !== 'https://example.com/docs') throw new Error(`unexpected url: ${url}`);
  console.log(`TypeScript WebViewClient example passed: url=${url}`);
}

main();
