import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DirectError, ModStatus, NvServiceRegistry } from '@nativeview/host';
import { ClipboardClient } from '../web.ts';

test('importing @nativeview/clipboard auto-registers zero-arg ClipboardClient()', async () => {
  // Minimal browser navigator.clipboard shim for Node test runner.
  let stored = '';
  const origDescriptor = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      clipboard: {
        writeText: async (text: string) => {
          stored = text;
        },
        readText: async () => stored,
      },
    },
  });

  try {
    NvServiceRegistry.restoreDefaults();
    const client = new ClipboardClient();
    await client.writeTextAsync('nv-ts-autoregister-ok');
    assert.equal(await client.readTextAsync(), 'nv-ts-autoregister-ok');

    // Unconfigured error parity: ModStatus.Unsupported (-2) + actionable package name.
    NvServiceRegistry.clear();
    const unconfigured = new ClipboardClient();
    assert.throws(
      () => unconfigured.hasText(),
      (err: unknown) =>
        err instanceof DirectError &&
        err.code === ModStatus.Unsupported &&
        err.message.includes('@nativeview/clipboard'),
    );
  } finally {
    NvServiceRegistry.restoreDefaults();
    if (origDescriptor) {
      Object.defineProperty(globalThis, 'navigator', origDescriptor);
    } else {
      delete (globalThis as { navigator?: unknown }).navigator;
    }
  }
});
