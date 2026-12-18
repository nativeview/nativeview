import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  WireWriter,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  WebAuthClient,
  WebAuthMethods,
  WebAuthOutcome,
  decodeWebAuthRequestWire,
  encodeWebAuthResultWire,
  type WebAuthProvider,
  type WebAuthRequest,
  type WebAuthResult,
} from '../index.ts';

class MemoryWebAuthProvider implements WebAuthProvider {
  deferred = false;
  private pending: {
    id: number;
    resolve: (v: WebAuthResult) => void;
    reject: (e: unknown) => void;
  } | null = null;

  canAuthenticate(): boolean {
    return true;
  }

  authenticate(request: WebAuthRequest, requestId: number): Promise<WebAuthResult> {
    if (!request.url.startsWith('https://') || request.callbackScheme.length === 0) {
      return Promise.reject(new DirectError(ModStatus.InvalidArg, 'invalid request'));
    }
    if (!this.deferred) {
      return Promise.resolve({
        outcome: WebAuthOutcome.Completed,
        callbackUrl: `${request.callbackScheme}://callback?code=ts-code&state=s1`,
      });
    }
    return new Promise<WebAuthResult>((resolve, reject) => {
      this.pending = { id: requestId, resolve, reject };
    });
  }

  cancelSession(): void {
    const p = this.pending;
    this.pending = null;
    p?.resolve({ outcome: WebAuthOutcome.Cancelled, callbackUrl: null });
  }

  cancel(requestId: number): void {
    if (this.pending && this.pending.id === requestId) {
      const p = this.pending;
      this.pending = null;
      p.reject(new DirectError(ModStatus.Cancelled, 'cancelled'));
    }
  }
}

class MockWebAuthTransport implements NvServiceTransport {
  readonly provider: MemoryWebAuthProvider;
  private nextId = 1;

  constructor(provider: MemoryWebAuthProvider) {
    this.provider = provider;
  }

  invokeSync(serviceId: number, methodId: number, _request: Uint8Array): Uint8Array {
    if (serviceId !== WebAuthClient.SERVICE_ID) {
      throw new DirectError(ModStatus.Unsupported, 'wrong service');
    }
    if (methodId === WebAuthMethods.canAuthenticate) {
      const w = new WireWriter();
      w.putBool(this.provider.canAuthenticate());
      return w.toBytes();
    }
    if (methodId === WebAuthMethods.cancelSession) {
      this.provider.cancelSession();
      return new Uint8Array(0);
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
  ): Promise<Uint8Array> {
    if (serviceId !== WebAuthClient.SERVICE_ID || methodId !== WebAuthMethods.authenticate) {
      throw new DirectError(ModStatus.Unsupported, 'unknown async');
    }
    const r = new WireReader(request);
    const req = decodeWebAuthRequestWire(r);
    r.requireEnd();
    const res = await this.provider.authenticate(req, this.nextId++);
    const w = new WireWriter();
    encodeWebAuthResultWire(w, res);
    return w.toBytes();
  }

  async *events(_serviceId: number, _signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {}
}

test('WebAuthClient over registered in-process provider handles auth, cancelSession, and AbortSignal', async () => {
  const provider = new MemoryWebAuthProvider();
  NvServiceRegistry.registerProvider(WebAuthClient.SERVICE_ID, provider);
  try {
    const client = new WebAuthClient();
    assert.equal(client.canAuthenticate(), true);

    const req: WebAuthRequest = {
      url: 'https://idp.example.com/authorize?state=s1',
      callbackScheme: 'nvauth',
      ephemeralSession: true,
    };
    const res = await client.authenticate(req);
    assert.equal(res.outcome, WebAuthOutcome.Completed);
    assert.equal(res.callbackUrl, 'nvauth://callback?code=ts-code&state=s1');

    provider.deferred = true;
    const ac = new AbortController();
    const aborted = client.authenticate(req, { signal: ac.signal });
    ac.abort();
    await assert.rejects(
      aborted,
      (e: unknown) => e instanceof DirectError && e.code === ModStatus.Cancelled,
    );

    const pending = client.authenticate(req);
    client.cancelSession();
    const cancelled = await pending;
    assert.equal(cancelled.outcome, WebAuthOutcome.Cancelled);
    assert.equal(cancelled.callbackUrl, null);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('WebAuthClient.fromTransport over MockWebAuthTransport round-trips', async () => {
  const provider = new MemoryWebAuthProvider();
  const client = WebAuthClient.fromTransport(new MockWebAuthTransport(provider));
  assert.equal(client.canAuthenticate(), true);
  const res = await client.authenticate({
    url: 'https://idp.example.com/authorize?state=s1',
    callbackScheme: 'nvauth',
    ephemeralSession: true,
  });
  assert.equal(res.outcome, WebAuthOutcome.Completed);
  assert.equal(res.callbackUrl, 'nvauth://callback?code=ts-code&state=s1');
});
