import test from 'node:test';
import assert from 'node:assert/strict';
import { createBiometricsHost } from './host.js';

test('server extensions and parent RP survive, conditional assertion aborts exactly once', async () => {
  globalThis.PublicKeyCredential = {
    parseCreationOptionsFromJSON: x => x, parseRequestOptionsFromJSON: x => x,
    isConditionalMediationAvailable: async () => true,
  };
  let created, requested;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { credentials: {
    async create(options) {
      created = options.publicKey;
      return { toJSON: () => ({ id: 'key', response: { attestationObject: 'YQ' } }) };
    },
    get(options) {
      requested = options;
      return new Promise((_, reject) => options.signal.addEventListener('abort', () => reject(options.signal.reason)));
    },
  } } });
  const host = createBiometricsHost(undefined, { fail: code => new Error(String(code)), Cancelled: -6,
    fromDomError: e => e });
  assert.equal(await host.isConditionalMediationAvailable(1), true);
  const input = { rpId: 'example.com', optionsJson: JSON.stringify({
    challenge: 'YQ', rp: { name: 'Example' }, extensions: { credProps: true },
  }), userVerification: 0, residentKey: 0 };
  assert.equal(JSON.parse(await host.createPasskey(input, 2)).id, 'key');
  assert.equal(created.rp.id, 'example.com');
  assert.equal(created.extensions.credProps, true);
  assert.equal(created.authenticatorSelection.residentKey, 'required');
  const pending = host.authenticatePasskey({ ...input, conditional: true }, 3);
  assert.equal(requested.mediation, 'conditional');
  assert.equal(requested.publicKey.userVerification, 'required');
  assert.equal(requested.publicKey.rpId, 'example.com');
  host.cancel(2);
  assert.equal(requested.signal.aborted, false);
  host.cancel(3);
  host.cancel(3);
  await assert.rejects(pending, /-6/);
});

test('legacy WebAuthn accepts binary identifiers and rejects an unrelated relying party', async () => {
  globalThis.PublicKeyCredential = {};
  globalThis.location = { hostname: 'sign.example.com' };
  let calls = 0;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { credentials: {
    async get({ publicKey }) {
      calls++;
      assert.deepEqual([...publicKey.challenge], [255]);
      assert.deepEqual([...publicKey.allowCredentials[0].id], [1]);
      return { rawId: Uint8Array.of(1).buffer, type: 'public-key',
        response: { authenticatorData: Uint8Array.of(2).buffer, clientDataJSON: Uint8Array.of(3).buffer,
          signature: Uint8Array.of(4).buffer, userHandle: null }, getClientExtensionResults: () => ({}) };
    },
  } } });
  const host = createBiometricsHost(undefined, { fail: code => new Error(String(code)), InvalidArg: -4,
    fromDomError: e => e });
  const input = { rpId: 'example.com', optionsJson: JSON.stringify({ rpId: 'EXAMPLE.COM', challenge: '_w',
    allowCredentials: [{ id: 'AQ', type: 'public-key' }] }), userVerification: 0 };
  const out = JSON.parse(await host.authenticatePasskey(input, 1));
  assert.equal(out.response.signature, 'BA');
  assert.equal(out.response.userHandle, null);
  for (const rpId of ['com', '127.0.0.1', 'badexample.com', 'https://example.com', 'example.com:443', '-.com', '']) {
    await assert.rejects(host.authenticatePasskey({ ...input, rpId }, 2), /-4/);
  }
  assert.equal(calls, 1);
});
