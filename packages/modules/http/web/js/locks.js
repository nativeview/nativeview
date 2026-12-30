// @ts-check

/**
 * Storage settings can block either the getter or the request. Once the callback has
 * started, even a SecurityError belongs to the operation and must never replay it.
 * @template T
 * @param {string} name
 * @param {LockOptions} options
 * @param {() => Promise<T>} run
 * @param {() => Promise<T>} [unavailable]
 */
export async function withWebLock(name, options, run, unavailable = run) {
  let locks;
  try { locks = globalThis.navigator?.locks; } catch { return unavailable(); }
  if (!locks?.request) return unavailable();
  let entered = false;
  try {
    return await locks.request(name, options, () => {
      entered = true;
      return run();
    });
  } catch (error) {
    if (!entered && error instanceof Error &&
        (error.name === 'SecurityError' || error.name === 'NotSupportedError')) return unavailable();
    throw error;
  }
}
