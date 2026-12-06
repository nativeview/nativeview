// @ts-check
/**
 * Browser implementation of the `Haptics` hybrid module (`impl = "host"`) over the Vibration API,
 * bound to Rust by the generated `nativeview_haptics::export_haptics_web_host!` glue and
 * type-checked against the generated `HybridHapticsHost` ([INV:web-host-generated-bindings]).
 *
 * Every style plays a static `navigator.vibrate` pattern in milliseconds. A call fails with
 * `Unsupported` when the API is missing (Safari, desktop Firefox) or the browser refuses the
 * pattern (`vibrate` returns `false`, e.g. without user activation) or throws. `vibrate` replaces
 * a running pattern, so a `#[batchable]` batch (one call per op) plays its last op.
 */

/** @typedef {import('../ts/haptics_hybrid.generated.ts').ImpactStyle} ImpactStyle */
/** @typedef {import('../ts/haptics_hybrid.generated.ts').NotificationHaptic} NotificationHaptic */

/**
 * A frozen pattern, passed to `vibrate` as is (browsers copy it; a mutating polyfill throws).
 * @param {number[]} pattern
 */
const ms = (...pattern) => /** @type {number[]} */ (Object.freeze(pattern));

/** Light, Medium, Heavy, Soft, Rigid. @type {Readonly<Record<ImpactStyle, number[]>>} */
const IMPACT_MS = Object.freeze({ 1: ms(10), 2: ms(20), 3: ms(35), 4: ms(8), 5: ms(25) });
/** Success, Warning, Error. @type {Readonly<Record<NotificationHaptic, number[]>>} */
const NOTIFICATION_MS = Object.freeze({ 1: ms(12, 40, 18), 2: ms(20, 40, 20), 3: ms(30, 30, 30, 30, 40) });
const SELECTION_MS = ms(6);

/** @type {import('../ts/haptics_hybrid.generated.ts').CreateHapticsHost} */
export const createHapticsHost = (_events, status) => {
  // Built once: browsers without the API take the failure path on every call, and a fresh
  // `Error` per call would capture a stack each time.
  const unsupported = status.fail(status.Unsupported, 'navigator.vibrate is unavailable or refused the pattern');
  /** @param {number[] | undefined} pattern */
  const play = (pattern) => {
    // Rust only passes valid discriminants; this guards JS embedders of `createHapticsHost`.
    if (pattern === undefined) throw status.fail(status.InvalidArg, 'unknown haptic style');
    let played = false;
    try {
      played = typeof navigator === 'object' && navigator !== null && typeof navigator.vibrate === 'function'
        && Boolean(navigator.vibrate(pattern));
    } catch {
      // A throwing `vibrate` (sandboxed frame, permissions policy) is a refusal.
    }
    if (!played) throw unsupported;
  };
  return {
    impact: (style) => play(IMPACT_MS[style]),
    notification: (kind) => play(NOTIFICATION_MS[kind]),
    selection: () => play(SELECTION_MS),
  };
};
