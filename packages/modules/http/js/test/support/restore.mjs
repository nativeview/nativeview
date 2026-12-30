import assert from 'node:assert/strict';
import { TransferStateCode } from '../../../web/js/transfer.js';
import { HttpStatus } from '../../../web/js/transport.js';
import { busyReload } from './background.mjs';

const { Cancelled, Completed, Failed, Queued } = TransferStateCode;

async function locks(page) {
  return page.run(`navigator.locks.query().then(({ held, pending }) =>
    [...held, ...pending].filter(lock => lock.name.startsWith('nv-http')))`);
}

export function restoreTests({ inChrome, at, startGated }) {
  for (const action of ['finish', 'close', 'deadline', 'late cancel', 'pause', 'foreground pause', 'repeat pause']) {
    inChrome('a stalled restore handles ' + action, async (page, t) => {
      const { run } = page;
      const { key, response, retained, requests } = await startGated(page, 'stalled', !action.endsWith('pause'));
      const staged = await run(`stageRestore('${action}')`);
      assert.equal(staged.key, key);
      if (action === 'finish') {
        response.end('ok');
        await retained;
        assert.equal(await run(`reportRegistered(${JSON.stringify(key)})`), false);
      }
      if (action === 'finish' || action === 'close') {
        const done = await run(`bounded(replaceStalled(${action === 'close'}), 10000)`);
        await run('releaseRestore()');
        t.diagnostic(JSON.stringify({ staged, done, requests: requests() }));
        assert.equal(done?.state, Completed);
        assert.equal(done.statusCode, 200);
        assert.deepEqual(requests(), [['POST', '/gate', 'v1'], ['POST', '/target', 'v2']]);
      }
      if (action !== 'finish') {
        const aborted = await run('bounded(reportAborted)');
        const registered = await run(`reportRegistered(${JSON.stringify(key)})`);
        t.diagnostic(JSON.stringify({ staged, aborted, registered }));
        if (action === 'repeat pause') {
          assert.ok(staged.first.length);
          assert.deepEqual(staged.second, staged.first);
        } else if (action.endsWith('pause')) {
          assert.deepEqual(staged.pause, { code: HttpStatus.Unsupported });
          assert.equal(staged.before, Queued);
        } else if (action === 'deadline' || action === 'late cancel') {
          assert.equal(staged.timeout.state, Failed);
          assert.equal(staged.timeout.errorMessage, 'timeout');
        }
        assert.equal(aborted, key);
        assert.equal(registered, false);
        if (action !== 'close') assert.equal(requests().length, 1);
      }
      assert.deepEqual(await locks(page), []);
    });
  }

  for (const [result, delay] of [['app-wait-abort', 0], ['app-wait-abort', 300], ['abort', 0], ['app-wait-error', 0], ['http-500', 0]]) {
    inChrome(`busy reload observes ${result} at ${delay} ms and releases every lock`, async (page, t) => {
      const abort = result.endsWith('abort');
      const peer = abort && await page.newTab();
      if (peer) await peer.open(at.page + '/?abort');
      await page.cdp.send('Page.bringToFront');
      await page.cdp.send('Runtime.addBinding', { name: 'lookingUp' });
      // A cross-origin response without CORS headers gives Chrome a terminal
      // fetch-error. Dropping the connection can instead schedule a retry.
      const error = result === 'app-wait-error';
      const { key, response, requests } = await startGated(page, result, true, error ? at.other : at.page);
      if (peer) {
        // The peer already owns a handle. Only abort(), never a second
        // asynchronous lookup, should be scheduled relative to the busy tab.
        const active = await peer.run(`navigator.serviceWorker.ready.then(r =>
          r.backgroundFetch.get(${JSON.stringify(key)})).then(reg => {
            window.abortOriginal = () => reg.abort();
            return reg.id;
          })`);
        assert.equal(active, key);
      }
      const done = await busyReload(page, result, delay, async () => {
        if (peer) assert.equal(await peer.run('abortOriginal()'), true);
        else if (result === 'http-500') response.writeHead(500).end('error');
        else response.end('no CORS headers');
      });
      const observed = result.startsWith('app-wait') && await page.run('bounded(appWait)');
      const registered = await page.run(`reportRegistered(${JSON.stringify(key)})`);
      const outstanding = await locks(page);
      t.diagnostic(JSON.stringify({ done, outstanding, observed, registered, requests: requests() }));
      if (result.startsWith('app-wait')) {
        assert.deepEqual(observed, abort ? { appWait: 'backgroundfetchabort', reason: 'aborted' }
          : { appWait: 'backgroundfetchfail', reason: 'fetch-error' });
      }
      assert.equal(registered, false);
      assert.equal(done.delegated, true);
      assert.equal(done.state, abort ? Cancelled : Failed);
      assert.equal(done.statusCode, result === 'http-500' ? 500 : null);
      if (error) assert.equal(done.errorMessage, 'fetch-error');
      if (result === 'http-500') assert.equal(done.errorMessage, 'HTTP 500');
      assert.deepEqual(outstanding, []);
      assert.deepEqual(requests(), [['POST', '/gate', 'v1']]);
    });
  }
}
