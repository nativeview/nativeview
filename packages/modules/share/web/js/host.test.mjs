import assert from 'node:assert/strict';
import test from 'node:test';

import { createShareHost } from './host.js';

function makeRuntime() {
  return {
    Unsupported: -2,
    PermissionDenied: -3,
    InvalidArg: -4,
    IoError: -7,
    fail(code, message) {
      const err = new Error(message);
      err.code = code;
      return err;
    },
    fromDomError(err, fallback) {
      const out = new Error(String(err));
      out.code = fallback;
      return out;
    },
  };
}

function withNavigator(fakeNav, fn) {
  const origDesc = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    writable: true,
    value: fakeNav,
  });
  return Promise.resolve()
    .then(fn)
    .finally(() => {
      if (origDesc) {
        Object.defineProperty(globalThis, 'navigator', origDesc);
      } else {
        delete globalThis.navigator;
      }
    });
}

test('missing navigator.share reports canShare=false and Unsupported on share', async () => {
  const rt = makeRuntime();
  const host = createShareHost(undefined, rt);
  await withNavigator({}, async () => {
    assert.equal(host.canShare(), false);
    await assert.rejects(
      () =>
        host.share({
          title: 'NativeView',
          text: 'Hello',
          url: 'https://nativeview.org',
          filePaths: [],
          subject: null,
        }),
      (err) => err.code === rt.Unsupported,
    );
  });
});

test('navigator.share resolves to Completed and maps AbortError/NotAllowedError cleanly', async () => {
  const rt = makeRuntime();
  const host = createShareHost(undefined, rt);
  const calls = [];
  await withNavigator(
    {
      canShare: () => true,
      share: async (data) => {
        calls.push(data);
        if (data.text === 'abort') {
          const e = new Error('cancelled');
          e.name = 'AbortError';
          throw e;
        }
        if (data.text === 'denied') {
          const e = new Error('gesture required');
          e.name = 'NotAllowedError';
          throw e;
        }
        if (data.text === 'data-err') {
          const e = new Error('bad data');
          e.name = 'DataError';
          throw e;
        }
      },
    },
    async () => {
      assert.equal(host.canShare(), true);
      const ok = await host.share({
        title: 'Release',
        text: 'Hello world',
        url: 'https://nativeview.org',
        filePaths: [],
        subject: null,
      });
      assert.deepEqual(ok, { outcome: 1, activityType: 'web.share' });
      assert.deepEqual(calls[0], {
        title: 'Release',
        text: 'Hello world',
        url: 'https://nativeview.org',
      });

      const dismissed = await host.share({
        title: null,
        text: 'abort',
        url: null,
        filePaths: [],
        subject: null,
      });
      assert.deepEqual(dismissed, { outcome: 2, activityType: null });

      await assert.rejects(
        () =>
          host.share({
            title: null,
            text: 'denied',
            url: null,
            filePaths: [],
            subject: null,
          }),
        (err) => err.code === rt.PermissionDenied,
      );

      await assert.rejects(
        () =>
          host.share({
            title: null,
            text: null,
            url: null,
            filePaths: ['/tmp/doc.pdf'],
            subject: null,
          }),
        (err) => err.code === rt.Unsupported,
      );

      await assert.rejects(
        () =>
          host.share({
            title: null,
            text: null,
            url: 'javascript:alert(1)',
            filePaths: [],
            subject: null,
          }),
        (err) => err.code === rt.InvalidArg,
      );

      for (const goodUrl of ['HTTPS://Example.org/a?b#c', 'http://x', 'mailto:a@b.c']) {
        const shared = await host.share({
          title: null,
          text: null,
          url: goodUrl,
          filePaths: [],
          subject: null,
        });
        assert.equal(shared.outcome, 1, goodUrl);
        assert.equal(calls.at(-1).url, goodUrl);
      }

      for (const badUrl of [
        'https:///',
        'http://?q=1',
        'https://#frag',
        'https://',
        'http://',
        'mailto:',
        'https://a b',
        'https://a\u00a0b',
        'https://a\tb',
        'ftp://x',
      ]) {
        await assert.rejects(
          () =>
            host.share({
              title: null,
              text: null,
              url: badUrl,
              filePaths: [],
              subject: null,
            }),
          (err) => err.code === rt.InvalidArg,
        );
      }

      // Empty title falls back to subject.
      await host.share({
        title: '',
        text: 'Body',
        url: null,
        filePaths: [],
        subject: 'Fallback Subject',
      });
      assert.equal(calls[calls.length - 1].title, 'Fallback Subject');

      // DataError maps explicitly to Unsupported.
      await assert.rejects(
        () =>
          host.share({
            title: null,
            text: 'data-err',
            url: null,
            filePaths: [],
            subject: null,
          }),
        (err) => err.code === rt.Unsupported,
      );
    },
  );
});
