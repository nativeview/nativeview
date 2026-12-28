// @ts-check
/** @typedef {import('../ts/permissions_hybrid.generated.js').Permission} Key */
/** @typedef {import('../ts/permissions_hybrid.generated.js').PermissionState} State */

/** @type {import('../ts/permissions_hybrid.generated.js').CreatePermissionsHost} */
export const createPermissionsHost = (events, rt) => {
  const nav = globalThis.navigator;
  /** @type {Map<Key, State>} */
  const states = new Map();
  /** @type {Map<Key, PermissionStatus>} */
  const watchers = new Map();
  /** @type {Map<Key, Promise<State>>} */
  const prompts = new Map();
  /** @type {Map<number, () => void>} */
  const waiters = new Map();
  let disposed = false;

  /** @param {Key} key @param {State} state */
  function update(key, state) {
    if (disposed) return state;
    const previous = states.get(key);
    states.set(key, state);
    if (previous !== undefined && previous !== state) events.changed(key, state);
    return state;
  }

  /** @param {Key} key @returns {Promise<State>} */
  async function check(key) {
    const name = ['camera', 'microphone', 'geolocation', 'notifications'][key];
    if (name && nav?.permissions?.query) {
      try {
        const status = await nav.permissions.query({ name: /** @type {PermissionName} */ (name) });
        if (disposed) throw rt.fail(rt.Cancelled, 'Disposed');
        const old = watchers.get(key);
        if (old) old.onchange = null;
        watchers.set(key, status);
        const sync = () => update(key, status.state === 'granted' ? 1 : status.state === 'denied' ? 3 : 0);
        status.onchange = sync;
        return sync();
      } catch (e) {
        if (disposed) throw e;
        // Safari supports a subset of query descriptors.
      }
    }
    if (key === 3 && globalThis.Notification) {
      return update(key, Notification.permission === 'granted' ? 1 : Notification.permission === 'denied' ? 3 : 0);
    }
    if ((key <= 1 && nav?.mediaDevices) || (key === 2 && nav?.geolocation)) return update(key, states.get(key) ?? 0);
    return update(key, 6);
  }

  /** @param {Key} key @returns {Promise<State>} */
  async function prompt(key) {
    try {
      if (key <= 1 && nav?.mediaDevices) {
        const stream = await nav.mediaDevices.getUserMedia({ video: key === 0, audio: key === 1 });
        for (const track of stream.getTracks()) track.stop();
        return update(key, 1);
      }
      if (key === 2 && nav?.geolocation) {
        await new Promise((resolve, reject) => nav.geolocation.getCurrentPosition(resolve, reject));
        return update(key, 1);
      }
      if (key === 3 && globalThis.Notification) {
        const state = await new Promise((resolve, reject) => {
          Notification.requestPermission(resolve)?.then(resolve, reject);
        });
        return update(key, state === 'granted' ? 1 : state === 'denied' ? 3 : 0);
      }
      return update(key, 6);
    } catch (e) {
      if ((e instanceof DOMException && e.name === 'NotAllowedError') ||
          (key === 2 && e && typeof e === 'object' && 'code' in e && e.code === 1)) return update(key, 2);
      throw rt.fromDomError(e, rt.IoError);
    }
  }

  /** @param {number} id @param {Promise<State>} pending @returns {Promise<State>} */
  function wait(id, pending) {
    return new Promise((resolve, reject) => {
      const cancel = () => {
        waiters.delete(id);
        reject(rt.fail(rt.Cancelled, 'Permission request cancelled'));
      };
      waiters.set(id, cancel);
      pending.then(resolve, reject).finally(() => {
        if (waiters.get(id) === cancel) waiters.delete(id);
      });
    });
  }
  return {
    check: (key, id) => wait(id, prompts.get(key) ?? check(key)),
    request(key, id) {
      let pending = prompts.get(key);
      if (!pending) {
        pending = prompt(key).finally(() => prompts.delete(key));
        prompts.set(key, pending);
      }
      return wait(id, pending);
    },
    openAppSettings: () => false,
    cancel: id => waiters.get(id)?.(),
    dispose() {
      disposed = true;
      for (const cancel of waiters.values()) cancel();
      for (const status of watchers.values()) status.onchange = null;
      watchers.clear();
    },
  };
};
