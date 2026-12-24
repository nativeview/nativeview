import {
  ModStatus,
  NvLocalEventHub,
  NvServiceRegistry,
  WireWriter,
  createHybridHostRuntime,
} from '@nativeview/host';
import {
  WebViewClient,
  WebViewEvents,
  type WebViewProvider,
} from '../web/ts/webview_hybrid.generated.ts';
import { createWebViewHost } from '../web/js/host.js';

export * from '../web/ts/webview_hybrid.generated.ts';
export * from './component.ts';
export * from './react.ts';
export {
  createWebViewHost,
  validateDataPartition,
  validateWebViewUrl,
  WEBVIEW_BIND_EVENT,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR,
} from '../web/js/host.js';

type DefaultWebView = { host: WebViewProvider; hub: NvLocalEventHub };
let _defaultWebView: DefaultWebView | null = null;

function ensureDefaultWebView(): DefaultWebView {
  if (!_defaultWebView) {
    const hub = new NvLocalEventHub();
    const host = createWebViewHost(
      {
        loadStart(_surface, sessionId, url) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putStr(url);
          hub.emit(WebViewClient.SERVICE_ID, WebViewEvents.loadStart, 0, w.toBytes());
          return ModStatus.Ok;
        },
        loadEnd(_surface, sessionId, url, canGoBack, canGoForward) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putStr(url);
          w.putBool(canGoBack);
          w.putBool(canGoForward);
          hub.emit(WebViewClient.SERVICE_ID, WebViewEvents.loadEnd, 0, w.toBytes());
          return ModStatus.Ok;
        },
        error(_surface, sessionId, code, message) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putI32(code);
          w.putStr(message);
          hub.emit(WebViewClient.SERVICE_ID, WebViewEvents.error, 0, w.toBytes());
          return ModStatus.Ok;
        },
        message(_surface, sessionId, body) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putStr(body);
          hub.emit(WebViewClient.SERVICE_ID, WebViewEvents.message, 0, w.toBytes());
          return ModStatus.Ok;
        },
      },
      createHybridHostRuntime(),
    );
    _defaultWebView = { host, hub };
  }
  return _defaultWebView;
}

NvServiceRegistry.registerDefaultProviderFactory(
  WebViewClient.SERVICE_ID,
  () => ensureDefaultWebView().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  WebViewClient.SERVICE_ID,
  () => ensureDefaultWebView().hub,
);
