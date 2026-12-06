// @ts-check
/**
 * Browser implementation of the `Haptics` hybrid module (`impl = "host"`) over the Vibration API,
 * bound to Rust by the generated `nativeview_haptics::export_haptics_web_host!` glue and
 * type-checked against the generated `HybridHapticsHost` ([INV:web-host-generated-bindings]).
 *
 * Every style plays a single-sourced PWM `navigator.vibrate` pattern in milliseconds imported
 * from `./nv_haptics_web_policy.generated.js` (`HAPTICS_WEB_POLICY`, [INV:host-policy-single-source]).
 * A call fails with `Unsupported` when the API is missing (Safari, desktop Firefox) or the browser
 * refuses the pattern (`vibrate` returns `false`, e.g. without user activation) or throws.
 * `prepare` validates the style and checks API availability without vibrating.
 */

import { NvHapticsWebPolicy } from './nv_haptics_web_policy.generated.js';

/** @typedef {import('../ts/haptics_hybrid.generated.ts').ImpactStyle} ImpactStyle */
/** @typedef {import('../ts/haptics_hybrid.generated.ts').NotificationHaptic} NotificationHaptic */
/** @typedef {import('../ts/haptics_hybrid.generated.ts').InteractionHaptic} InteractionHaptic */
/** @typedef {import('../ts/haptics_hybrid.generated.ts').HapticStyle} HapticStyle */

/** Light, Medium, Heavy, Soft, Rigid. @type {Readonly<Record<ImpactStyle, number[]>>} */
const IMPACT_MS = Object.freeze({
  1: NvHapticsWebPolicy.impactLightMs,
  2: NvHapticsWebPolicy.impactMediumMs,
  3: NvHapticsWebPolicy.impactHeavyMs,
  4: NvHapticsWebPolicy.impactSoftMs,
  5: NvHapticsWebPolicy.impactRigidMs,
});
/** Success, Warning, Error. @type {Readonly<Record<NotificationHaptic, number[]>>} */
const NOTIFICATION_MS = Object.freeze({
  1: NvHapticsWebPolicy.notificationSuccessMs,
  2: NvHapticsWebPolicy.notificationWarningMs,
  3: NvHapticsWebPolicy.notificationErrorMs,
});
/** ToggleOn, ToggleOff, LongPress. @type {Readonly<Record<InteractionHaptic, number[]>>} */
const INTERACTION_MS = Object.freeze({
  1: NvHapticsWebPolicy.interactionToggleOnMs,
  2: NvHapticsWebPolicy.interactionToggleOffMs,
  3: NvHapticsWebPolicy.interactionLongPressMs,
});
const SELECTION_MS = NvHapticsWebPolicy.selectionMs;

/** @param {number} style */
const isValidStyle = (style) => Number.isInteger(style) && style >= 1 && style <= 12;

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
    interaction: (kind) => play(INTERACTION_MS[kind]),
    prepare: (style) => {
      if (!isValidStyle(style)) throw status.fail(status.InvalidArg, 'unknown haptic style');
      const hasVibrate = typeof navigator === 'object' && navigator !== null && typeof navigator.vibrate === 'function';
      if (!hasVibrate) throw unsupported;
    },
  };
};
