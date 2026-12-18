import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  SecureStoreClient,
  SecureStoreMethods,
  type SecureStoreProvider,
} from '../index.ts';

function validateKey(service: string, account: string): void {
  if (!service || !account || service.includes('\0') || account.includes('\0')) {
    throw new DirectError(ModStatus.InvalidArg, 'service and account must be non-empty without NUL');
  }
}

function createMemoryProvider(): SecureStoreProvider {
  const map = new Map<string, Uint8Array>();
  return {
    get(service, account) {
      validateKey(service, account);
      const v = map.get(`${service}\0${account}`);
      return v ? new Uint8Array(v) : null;
    },
    set(service, account, secret) {
      validateKey(service, account);
      map.set(`${service}\0${account}`, new Uint8Array(secret));
    },
    delete(service, account) {
      validateKey(service, account);
      return map.delete(`${service}\0${account}`);
    },
  };
}

class MockSecureStoreTransport implements NvServiceTransport {
  private readonly backing = createMemoryProvider();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    assert.equal(serviceId, SecureStoreClient.SERVICE_ID);
    const r = new WireReader(request);
    const svc = r.readStr();
    const acct = r.readStr();
    switch (methodId) {
      case SecureStoreMethods.get: {
        r.requireEnd();
        const v = this.backing.get(svc, acct);
        if (v === null) return new Uint8Array([0]);
        const out = new Uint8Array(1 + v.length);
        out[0] = 1;
        out.set(v, 1);
        return out;
      }
      case SecureStoreMethods.set: {
        const sec = r.readBytes();
        r.requireEnd();
        this.backing.set(svc, acct, sec);
        return new Uint8Array(0);
      }
      case SecureStoreMethods.delete: {
        r.requireEnd();
        return new Uint8Array([this.backing.delete(svc, acct) ? 1 : 0]);
      }
      default:
        throw new DirectError(ModStatus.Unsupported, 'unknown method');
    }
  }

  invokeAsync(): Promise<Uint8Array> {
    return Promise.reject(new DirectError(ModStatus.Unsupported, 'sync-only'));
  }

  async *events(): AsyncIterable<{ serviceId: number; eventId: number; flags: number; payload: Uint8Array }> {}
}

function exercise(client: SecureStoreClient): void {
  assert.equal(client.get('com.example.app', 'token'), null);
  const bin = new Uint8Array([0x00, 0x01, 0x7f, 0xff, 0x42]);
  client.set('com.example.app', 'token', bin);
  assert.deepEqual(client.get('com.example.app', 'token'), bin);

  client.set('com.example.app', 'empty', new Uint8Array(0));
  assert.deepEqual(client.get('com.example.app', 'empty'), new Uint8Array(0));

  assert.throws(
    () => client.get('', 'token'),
    (err: unknown) => err instanceof DirectError && err.code === ModStatus.InvalidArg,
  );
  assert.equal(client.delete('com.example.app', 'token'), true);
  assert.equal(client.delete('com.example.app', 'token'), false);
  assert.equal(client.get('com.example.app', 'token'), null);
}

test('SecureStoreClient with registered in-process provider round-trips secrets', () => {
  NvServiceRegistry.registerProvider(SecureStoreClient.SERVICE_ID, createMemoryProvider());
  try {
    exercise(new SecureStoreClient());
  } finally {
    NvServiceRegistry.clear();
  }
});

test('SecureStoreClient.fromTransport over MockSecureStoreTransport round-trips secrets', () => {
  exercise(SecureStoreClient.fromTransport(new MockSecureStoreTransport()));
});
