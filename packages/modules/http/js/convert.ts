// Conversions between the types of the generated client and those of the browser code.
import * as _nv from '@nativeview/host';
import { HttpMethod, HttpSchemePolicy, type HttpProtocol, type HttpRequest } from '../web/ts/http_hybrid.generated.ts';
import { isHttpStatusError, type BrowserHttpRequest } from '../web/js/fetch.js';
import type { BrowserHttpMetrics } from '../web/js/metrics.js';

export const HTTP_METHOD_NAMES: Record<number, string> = {
  [HttpMethod.Get]: 'GET',
  [HttpMethod.Post]: 'POST',
  [HttpMethod.Put]: 'PUT',
  [HttpMethod.Patch]: 'PATCH',
  [HttpMethod.Delete]: 'DELETE',
  [HttpMethod.Head]: 'HEAD',
  [HttpMethod.Options]: 'OPTIONS',
};

export function statusCodeFromError(err: unknown): number {
  if (isHttpStatusError(err)) {
    return (err as { code: number }).code;
  }
  if (err instanceof _nv.DirectError) {
    return err.code;
  }
  if (err instanceof _nv.WireCodecError) {
    return _nv.ModStatus.Codec;
  }
  return _nv.ModStatus.IoError;
}

export const SCHEME_NAMES = {
  [HttpSchemePolicy.HttpAndHttps]: 'HttpAndHttps',
  [HttpSchemePolicy.HttpsOnly]: 'HttpsOnly',
  [HttpSchemePolicy.HttpsOrLoopbackHttp]: 'HttpsOrLoopbackHttp',
} as const satisfies Record<HttpSchemePolicy, BrowserHttpRequest['schemePolicy']>;

export function toBrowserRequest(req: HttpRequest, schemePolicy: NonNullable<BrowserHttpRequest['schemePolicy']>): BrowserHttpRequest {
  return {
    schemePolicy,
    method: HTTP_METHOD_NAMES[req.method] ?? 'GET',
    customMethod: req.customMethod,
    url: req.url,
    headers: req.headers,
    body: req.body,
    bodySource: req.bodySource,
    timeoutMs: req.timeoutMs,
    readTimeoutMs: req.readTimeoutMs,
    maxResponseBytes: req.maxResponseBytes,
    followRedirects: req.followRedirects,
    redirectPolicyOverride: req.redirectPolicyOverride,
    cachePolicyOverride: req.cachePolicyOverride,
    webOptions: req.webOptions,
  };
}

export function toWireMetrics(m: BrowserHttpMetrics) {
  return {
    dnsMs: m.dnsMs,
    connectMs: m.connectMs,
    tlsMs: m.tlsMs,
    requestSendMs: m.requestSendMs,
    ttfbMs: m.ttfbMs,
    responseReadMs: m.responseReadMs,
    totalMs: m.totalMs,
    protocol: m.protocol as HttpProtocol,
    reusedConnection: m.reusedConnection,
    proxyUsed: m.proxyUsed,
    fromCache: m.fromCache,
    requestWireBytes: m.requestWireBytes,
    responseWireBytes: m.responseWireBytes,
    responseDecodedBytes: m.responseDecodedBytes,
    remoteIp: m.remoteIp,
  };
}
