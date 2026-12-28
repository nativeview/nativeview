// @ts-check
/** @typedef {import('../ts/network_hybrid.generated.js').NetworkStatus} NetworkStatus */
/** @typedef {EventTarget & {type?: string, saveData?: boolean}} Connection */

/** @type {import('../ts/network_hybrid.generated.js').CreateNetworkHost} */
export const createNetworkHost = (events) => {
  const nav = /** @type {Navigator & {connection?: Connection}} */ (globalThis.navigator);
  const connection = nav?.connection;
  /** @returns {NetworkStatus} */
  function read() {
    const online = nav?.onLine === true && connection?.type !== 'none';
    const type = connection?.type;
    return Object.freeze({
      online,
      link: !online ? 0 : type === 'wifi' ? 1 : type === 'cellular' ? 2 : type === 'ethernet' ? 3 : 5,
      metered: online && type === 'cellular',
      constrained: online && connection?.saveData === true,
      expensive: online && type === 'cellular',
    });
  }
  const target = globalThis.window ?? globalThis;
  let current = read();
  events.changed(current);
  function update() {
    const next = read();
    if (current.online === next.online && current.link === next.link && current.metered === next.metered &&
        current.expensive === next.expensive && current.constrained === next.constrained) return;
    current = next;
    events.changed(current);
  }
  for (const name of ['online', 'offline', 'pageshow']) target.addEventListener?.(name, update);
  connection?.addEventListener('change', update);
  return {
    status: () => current,
    dispose() {
      for (const name of ['online', 'offline', 'pageshow']) target.removeEventListener?.(name, update);
      connection?.removeEventListener('change', update);
    },
  };
};
