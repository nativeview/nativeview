import test from 'node:test';
import assert from 'node:assert/strict';
import { createAppLifecycleHost } from './host.js';

function makeDomEnv() {
  const winListeners = new Map();
  const win = new EventTarget();
  const origAdd = win.addEventListener.bind(win);
  const origRemove = win.removeEventListener.bind(win);
  win.addEventListener = (type, fn, opts) => {
    winListeners.set(type, (winListeners.get(type) ?? 0) + 1);
    return origAdd(type, fn, opts);
  };
  win.removeEventListener = (type, fn, opts) => {
    winListeners.set(type, Math.max(0, (winListeners.get(type) ?? 0) - 1));
    return origRemove(type, fn, opts);
  };

  const doc = Object.assign(new EventTarget(), {
    visibilityState: 'visible',
    hasFocus: () => true,
  });

  globalThis.window = win;
  globalThis.document = doc;
  return { win, doc, winListeners };
}

test('visibility, focus, pagehide/pageshow persisted, and dynamic beforeunload teardown', () => {
  const { win, doc, winListeners } = makeDomEnv();
  const states = [];
  const transitions = [];
  const host = createAppLifecycleHost(
    {
      stateChanged: (s) => {
        states.push(s);
        return 0;
      },
      pageTransition: (t) => {
        transitions.push(t);
        return 0;
      },
      backgroundTask: () => 0,
    },
    {},
  );

  assert.equal(host.capabilities().supportsVisibility, true);
  assert.equal(host.capabilities().supportsBfcache, true);
  assert.equal(host.capabilities().supportsBackgroundTasks, false);
  assert.equal(host.state().state, 1); // Active
  assert.equal(winListeners.get('beforeunload') ?? 0, 0);

  // Blur -> Inactive, hidden -> Background
  win.dispatchEvent(new Event('blur'));
  assert.equal(host.state().state, 2);
  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));
  assert.equal(host.state().state, 3);
  assert.equal(host.state().visibility, 2);

  // pagehide (persisted = true -> Suspended) then pageshow (persisted = true -> Active)
  const hideEv = Object.assign(new Event('pagehide'), { persisted: true });
  win.dispatchEvent(hideEv);
  assert.equal(host.state().state, 4);
  assert.equal(host.state().persisted, true);

  doc.visibilityState = 'visible';
  const showEv = Object.assign(new Event('pageshow'), { persisted: true });
  win.dispatchEvent(showEv);
  assert.equal(transitions.length, 2);
  assert.equal(transitions[0].kind, 2);
  assert.equal(transitions[0].persisted, true);
  assert.equal(transitions[1].kind, 1);
  assert.equal(transitions[1].persisted, true);

  // Unload guards dynamically attach & detach beforeunload so bfcache stays intact when clean
  const g1 = host.registerUnloadGuard('unsaved draft');
  assert.equal(winListeners.get('beforeunload'), 1);
  assert.equal(host.state().hasUnloadGuard, true);
  assert.equal(host.state().activeGuardCount, 1);

  const beforeEv = new Event('beforeunload', { cancelable: true });
  win.dispatchEvent(beforeEv);
  assert.equal(beforeEv.defaultPrevented, true);

  assert.equal(host.unregisterUnloadGuard(g1), true);
  assert.equal(host.unregisterUnloadGuard(g1), false);
  assert.equal(winListeners.get('beforeunload'), 0);
  assert.equal(host.state().hasUnloadGuard, false);

  // Background tasks cleanly report unsupported no-op on Web
  assert.equal(host.scheduleBackgroundTask({ taskId: 'com.app.sync' }), false);
  assert.equal(host.cancelBackgroundTask('com.app.sync'), false);

  // Dispose removes all listeners without leaks
  host.registerUnloadGuard('pending');
  assert.equal(winListeners.get('beforeunload'), 1);
  host.dispose?.();
  assert.equal(winListeners.get('beforeunload'), 0);
  const countBefore = states.length;
  win.dispatchEvent(new Event('blur'));
  assert.equal(states.length, countBefore);
});
