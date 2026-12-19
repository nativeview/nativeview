import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DirectError, ModStatus, NvServiceRegistry } from '@nativeview/host';
import { SystemEnvClient } from '../web.ts';

test('importing @nativeview/system-env auto-registers zero-arg SystemEnvClient() + events', async () => {
  try {
    NvServiceRegistry.restoreDefaults();
    const client = new SystemEnvClient();
    const theme = client.getTheme();
    const locale = client.getLocale();
    assert.ok(theme.scaleFactorX100 >= 50);
    assert.ok(locale.tag.length > 0);

    // Retained initial themeChanged snapshot is delivered on subscribe.
    const ac = new AbortController();
    let gotEvent = false;
    for await (const ev of client.themeChanged(ac.signal)) {
      assert.ok(ev.snapshot.scaleFactorX100 >= 50);
      gotEvent = true;
      ac.abort();
      break;
    }
    assert.equal(gotEvent, true);

    // Unconfigured error parity on both methods and event streams.
    NvServiceRegistry.clear();
    const unconfigured = new SystemEnvClient();
    assert.throws(
      () => unconfigured.getTheme(),
      (err: unknown) =>
        err instanceof DirectError &&
        err.code === ModStatus.Unsupported &&
        err.message.includes('@nativeview/system-env'),
    );
    await assert.rejects(
      async () => {
        for await (const _ev of unconfigured.themeChanged()) {
          throw new Error('must throw instead of yielding');
        }
      },
      (err: unknown) =>
        err instanceof DirectError &&
        err.code === ModStatus.Unsupported &&
        err.message.includes('@nativeview/system-env'),
    );
  } finally {
    NvServiceRegistry.restoreDefaults();
  }
});
