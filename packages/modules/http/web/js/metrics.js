// @ts-check
/**
 * Per-phase `HttpTransactionMetrics` extraction from `PerformanceResourceTiming`.
 *
 * Gracefully handles cross-origin responses where `Timing-Allow-Origin` is absent
 * (zeroed phase timings and `transferSize === 0 && decodedBodySize === 0`).
 */

export const HttpProtocolCode = Object.freeze({
  Unknown: 0,
  Http10: 1,
  Http11: 2,
  Http2: 3,
  Http3: 4,
});

/**
 * @typedef {{
 *   dnsMs: number,
 *   connectMs: number,
 *   tlsMs: number,
 *   requestSendMs: number,
 *   ttfbMs: number,
 *   responseReadMs: number,
 *   totalMs: number,
 *   protocol: number,
 *   reusedConnection: boolean,
 *   proxyUsed: boolean,
 *   fromCache: boolean,
 *   requestWireBytes: bigint,
 *   responseWireBytes: bigint,
 *   responseDecodedBytes: bigint,
 *   remoteIp: string | null,
 * }} BrowserHttpMetrics
 */

/**
 * @typedef {{
 *   name?: string,
 *   startTime?: number,
 *   duration?: number,
 *   domainLookupStart?: number,
 *   domainLookupEnd?: number,
 *   connectStart?: number,
 *   connectEnd?: number,
 *   secureConnectionStart?: number,
 *   requestStart?: number,
 *   responseStart?: number,
 *   responseEnd?: number,
 *   nextHopProtocol?: string,
 *   transferSize?: number,
 *   encodedBodySize?: number,
 *   decodedBodySize?: number,
 * }} ResourceTimingLike
 */

/**
 * @typedef {{
 *   now?: () => number,
 *   getEntriesByName?: (name: string, type?: string) => ArrayLike<ResourceTimingLike>,
 *   getEntriesByType?: (type: string) => ArrayLike<ResourceTimingLike>,
 * }} PerformanceLike
 */

const MAX_U32 = 0xffff_ffff;

/**
 * @param {number} value
 * @returns {number}
 */
function clampU32(value) {
  if (!Number.isFinite(value) || value <= 0) return 0;
  const rounded = Math.round(value);
  return rounded > MAX_U32 ? MAX_U32 : rounded;
}

/**
 * @param {number} value
 * @returns {bigint}
 */
function toU64(value) {
  if (!Number.isFinite(value) || value <= 0) return 0n;
  return BigInt(Math.trunc(value));
}

/**
 * Maps `PerformanceResourceTiming.nextHopProtocol` to `HttpProtocol`.
 * @param {string | undefined | null} proto
 * @returns {number}
 */
export function parseNextHopProtocol(proto) {
  if (typeof proto !== 'string' || proto.length === 0) {
    return HttpProtocolCode.Unknown;
  }
  const p = proto.toLowerCase();
  if (p === 'h3' || p.startsWith('h3-') || p.startsWith('hq')) {
    return HttpProtocolCode.Http3;
  }
  if (p === 'h2' || p === 'h2c' || p.startsWith('h2-')) {
    return HttpProtocolCode.Http2;
  }
  if (p === 'http/1.1') {
    return HttpProtocolCode.Http11;
  }
  if (p === 'http/1.0') {
    return HttpProtocolCode.Http10;
  }
  return HttpProtocolCode.Unknown;
}

/**
 * The clock of the resource timings, or the wall clock where there is none.
 * @param {PerformanceLike | null | undefined} perf
 */
export function clockOf(perf) {
  return () => (typeof perf?.now === 'function' ? perf.now() : Date.now());
}

/**
 * Finds the most recent matching `PerformanceResourceTiming` entry for `urls`
 * whose `startTime` falls inside `[startMs - 50, endMs + 100]`.
 * @param {string[]} urls
 * @param {number} startMs
 * @param {number} endMs
 * @param {PerformanceLike | null | undefined} perf
 * @returns {ResourceTimingLike | null}
 */
function findMatchingResourceEntry(urls, startMs, endMs, perf) {
  if (!perf) return null;
  /** @type {ResourceTimingLike[]} */
  const candidates = [];
  if (typeof perf.getEntriesByName === 'function') {
    for (const u of urls) {
      if (!u) continue;
      const list = perf.getEntriesByName(u, 'resource');
      for (let i = 0; i < list.length; i += 1) {
        const entry = list[i];
        if (entry) candidates.push(entry);
      }
    }
  } else if (typeof perf.getEntriesByType === 'function') {
    const urlSet = new Set(urls.filter(Boolean));
    const list = perf.getEntriesByType('resource');
    for (let i = 0; i < list.length; i += 1) {
      const entry = list[i];
      if (entry && typeof entry.name === 'string' && urlSet.has(entry.name)) {
        candidates.push(entry);
      }
    }
  }
  if (candidates.length === 0) return null;

  const minStart = startMs - 50;
  const maxStart = endMs + 100;
  /** @type {ResourceTimingLike | null} */
  let best = null;
  let bestDist = Infinity;
  for (let i = candidates.length - 1; i >= 0; i -= 1) {
    const entry = candidates[i];
    if (!entry) continue;
    const t = typeof entry.startTime === 'number' ? entry.startTime : -1;
    if (t < minStart || t > maxStart) continue;
    const dist = Math.abs(t - startMs);
    if (dist < bestDist) {
      bestDist = dist;
      best = entry;
    }
  }
  return best;
}

/**
 * Extracts per-phase `HttpTransactionMetrics` from `PerformanceResourceTiming`, falling back
 * cleanly to monotonic wall-clock timing when timing entries are unavailable or TAO-restricted.
 * @param {{
 *   requestUrl: string,
 *   finalUrl?: string,
 *   startMs: number,
 *   endMs: number,
 *   decodedBytes?: number,
 *   requestWireBytes?: number,
 *   perf?: PerformanceLike | null,
 * }} params
 * @returns {BrowserHttpMetrics}
 */
export function extractResourceTimingMetrics(params) {
  const perf = params.perf === undefined ? globalThis.performance : params.perf;
  const decodedBytes = Math.max(0, Number(params.decodedBytes ?? 0));
  const requestWireBytes = Math.max(0, Number(params.requestWireBytes ?? 0));
  const fallbackTotalMs = clampU32(params.endMs - params.startMs);

  const urls =
    params.finalUrl && params.finalUrl !== params.requestUrl
      ? [params.finalUrl, params.requestUrl]
      : [params.requestUrl];
  const entry = findMatchingResourceEntry(urls, params.startMs, params.endMs, perf);

  if (!entry) {
    return {
      dnsMs: 0,
      connectMs: 0,
      tlsMs: 0,
      requestSendMs: 0,
      ttfbMs: 0,
      responseReadMs: 0,
      totalMs: fallbackTotalMs,
      protocol: HttpProtocolCode.Unknown,
      reusedConnection: false,
      proxyUsed: false,
      fromCache: false,
      requestWireBytes: toU64(requestWireBytes),
      responseWireBytes: toU64(decodedBytes),
      responseDecodedBytes: toU64(decodedBytes),
      remoteIp: null,
    };
  }

  const dnsStart = Number(entry.domainLookupStart ?? 0);
  const dnsEnd = Number(entry.domainLookupEnd ?? 0);
  const connStart = Number(entry.connectStart ?? 0);
  const connEnd = Number(entry.connectEnd ?? 0);
  const tlsStart = Number(entry.secureConnectionStart ?? 0);
  const reqStart = Number(entry.requestStart ?? 0);
  const respStart = Number(entry.responseStart ?? 0);
  const respEnd = Number(entry.responseEnd ?? 0);
  const transferSize = Number(entry.transferSize ?? 0);
  const encodedBodySize = Number(entry.encodedBodySize ?? 0);
  const decodedBodySize = Number(entry.decodedBodySize ?? 0);

  const dnsMs = dnsStart > 0 && dnsEnd > dnsStart ? clampU32(dnsEnd - dnsStart) : 0;
  let connectMs = 0;
  let tlsMs = 0;
  if (tlsStart > 0 && connStart > 0 && tlsStart >= connStart && connEnd >= tlsStart) {
    connectMs = clampU32(tlsStart - connStart);
    tlsMs = clampU32(connEnd - tlsStart);
  } else if (connStart > 0 && connEnd > connStart) {
    connectMs = clampU32(connEnd - connStart);
  }
  const ttfbMs = reqStart > 0 && respStart >= reqStart ? clampU32(respStart - reqStart) : 0;
  const responseReadMs =
    respStart > 0 && respEnd >= respStart ? clampU32(respEnd - respStart) : 0;

  let totalMs = fallbackTotalMs;
  if (respEnd > 0 && typeof entry.startTime === 'number' && respEnd >= entry.startTime) {
    totalMs = clampU32(respEnd - entry.startTime);
  } else if (typeof entry.duration === 'number' && entry.duration > 0) {
    totalMs = clampU32(entry.duration);
  }

  // Per W3C Resource Timing L2: TAO-blocked cross-origin sets both transferSize & decodedBodySize to 0,
  // whereas an exposed browser cache hit has transferSize === 0 && decodedBodySize > 0.
  const fromCache = transferSize === 0 && decodedBodySize > 0;
  const reusedConnection =
    !fromCache &&
    reqStart > 0 &&
    connStart > 0 &&
    connStart === connEnd &&
    dnsStart === dnsEnd;

  const wireBytes =
    transferSize > 0 ? transferSize : encodedBodySize > 0 ? encodedBodySize : decodedBytes;
  const outDecodedBytes = decodedBodySize > 0 ? decodedBodySize : decodedBytes;

  return {
    dnsMs,
    connectMs,
    tlsMs,
    requestSendMs: 0,
    ttfbMs,
    responseReadMs,
    totalMs,
    protocol: parseNextHopProtocol(entry.nextHopProtocol),
    reusedConnection,
    proxyUsed: false,
    fromCache,
    requestWireBytes: toU64(requestWireBytes),
    responseWireBytes: toU64(wireBytes),
    responseDecodedBytes: toU64(outDecodedBytes),
    remoteIp: null,
  };
}
