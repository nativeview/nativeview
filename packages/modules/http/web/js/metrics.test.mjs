import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  HttpProtocolCode,
  extractResourceTimingMetrics,
  parseNextHopProtocol,
} from './metrics.js';

test('parseNextHopProtocol maps h3, h2, http/1.1, http/1.0, and unknown values', () => {
  assert.equal(parseNextHopProtocol('h3'), HttpProtocolCode.Http3);
  assert.equal(parseNextHopProtocol('h3-29'), HttpProtocolCode.Http3);
  assert.equal(parseNextHopProtocol('hq-29'), HttpProtocolCode.Http3);
  assert.equal(parseNextHopProtocol('h2'), HttpProtocolCode.Http2);
  assert.equal(parseNextHopProtocol('h2c'), HttpProtocolCode.Http2);
  assert.equal(parseNextHopProtocol('http/1.1'), HttpProtocolCode.Http11);
  assert.equal(parseNextHopProtocol('HTTP/1.0'), HttpProtocolCode.Http10);
  assert.equal(parseNextHopProtocol(''), HttpProtocolCode.Unknown);
  assert.equal(parseNextHopProtocol(null), HttpProtocolCode.Unknown);
});

test('extractResourceTimingMetrics maps full PerformanceResourceTiming phases', () => {
  const perf = {
    getEntriesByName: (name) => [
      {
        name,
        startTime: 100,
        duration: 85,
        domainLookupStart: 102,
        domainLookupEnd: 110,
        connectStart: 110,
        connectEnd: 135,
        secureConnectionStart: 120,
        requestStart: 135,
        responseStart: 165,
        responseEnd: 185,
        nextHopProtocol: 'h3',
        transferSize: 1500,
        encodedBodySize: 1200,
        decodedBodySize: 2400,
      },
    ],
  };

  const m = extractResourceTimingMetrics({
    requestUrl: 'https://api.example.com/data',
    startMs: 99,
    endMs: 186,
    decodedBytes: 2400,
    requestWireBytes: 256,
    perf,
  });

  assert.equal(m.dnsMs, 8);
  assert.equal(m.connectMs, 10);
  assert.equal(m.tlsMs, 15);
  assert.equal(m.ttfbMs, 30);
  assert.equal(m.responseReadMs, 20);
  assert.equal(m.totalMs, 85);
  assert.equal(m.protocol, HttpProtocolCode.Http3);
  assert.equal(m.fromCache, false);
  assert.equal(m.reusedConnection, false);
  assert.equal(m.requestWireBytes, 256n);
  assert.equal(m.responseWireBytes, 1500n);
  assert.equal(m.responseDecodedBytes, 2400n);
});

test('extractResourceTimingMetrics detects browser cache hits and reused keep-alive connections', () => {
  const cachePerf = {
    getEntriesByType: () => [
      {
        name: 'https://cdn.example.com/app.js',
        startTime: 500,
        duration: 4,
        domainLookupStart: 500,
        domainLookupEnd: 500,
        connectStart: 500,
        connectEnd: 500,
        secureConnectionStart: 0,
        requestStart: 500,
        responseStart: 502,
        responseEnd: 504,
        nextHopProtocol: 'h2',
        transferSize: 0,
        encodedBodySize: 512,
        decodedBodySize: 1024,
      },
    ],
  };

  const cached = extractResourceTimingMetrics({
    requestUrl: 'https://cdn.example.com/app.js',
    startMs: 500,
    endMs: 505,
    decodedBytes: 1024,
    perf: cachePerf,
  });
  assert.equal(cached.fromCache, true);
  assert.equal(cached.reusedConnection, false);
  assert.equal(cached.protocol, HttpProtocolCode.Http2);

  const reusedPerf = {
    getEntriesByName: (name) => [
      {
        name,
        startTime: 600,
        duration: 12,
        domainLookupStart: 600,
        domainLookupEnd: 600,
        connectStart: 600,
        connectEnd: 600,
        secureConnectionStart: 0,
        requestStart: 601,
        responseStart: 610,
        responseEnd: 612,
        nextHopProtocol: 'http/1.1',
        transferSize: 400,
        encodedBodySize: 300,
        decodedBodySize: 300,
      },
    ],
  };

  const reused = extractResourceTimingMetrics({
    requestUrl: 'https://api.example.com/reuse',
    startMs: 600,
    endMs: 612,
    decodedBytes: 300,
    perf: reusedPerf,
  });
  assert.equal(reused.fromCache, false);
  assert.equal(reused.reusedConnection, true);
  assert.equal(reused.protocol, HttpProtocolCode.Http11);
});

test('extractResourceTimingMetrics handles cross-origin zeroed Timing-Allow-Origin entries cleanly', () => {
  // Cross-origin without TAO zeroes all phase timestamps AND transferSize/encodedBodySize/decodedBodySize.
  const taoBlockedPerf = {
    getEntriesByName: (name) => [
      {
        name,
        startTime: 1000,
        duration: 42,
        domainLookupStart: 0,
        domainLookupEnd: 0,
        connectStart: 0,
        connectEnd: 0,
        secureConnectionStart: 0,
        requestStart: 0,
        responseStart: 0,
        responseEnd: 1042,
        nextHopProtocol: '',
        transferSize: 0,
        encodedBodySize: 0,
        decodedBodySize: 0,
      },
    ],
  };

  const m = extractResourceTimingMetrics({
    requestUrl: 'https://cross-origin.example.org/resource',
    startMs: 1000,
    endMs: 1045,
    decodedBytes: 777,
    perf: taoBlockedPerf,
  });

  assert.equal(m.dnsMs, 0);
  assert.equal(m.connectMs, 0);
  assert.equal(m.tlsMs, 0);
  assert.equal(m.ttfbMs, 0);
  assert.equal(m.responseReadMs, 0);
  assert.equal(m.totalMs, 42);
  assert.equal(m.protocol, HttpProtocolCode.Unknown);
  assert.equal(m.fromCache, false, 'TAO-blocked cross-origin must NOT be misclassified as fromCache');
  assert.equal(m.reusedConnection, false);
  assert.equal(m.responseDecodedBytes, 777n);
  assert.equal(m.responseWireBytes, 777n);

  // Missing performance API falls back gracefully to monotonic delta
  const fallback = extractResourceTimingMetrics({
    requestUrl: 'https://example.com/none',
    startMs: 10,
    endMs: 37,
    decodedBytes: 99,
    requestWireBytes: 12,
    perf: null,
  });
  assert.equal(fallback.totalMs, 27);
  assert.equal(fallback.requestWireBytes, 12n);
  assert.equal(fallback.responseDecodedBytes, 99n);
});
