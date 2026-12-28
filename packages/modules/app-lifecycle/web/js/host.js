// @ts-check
/** @typedef {import('../ts/app_lifecycle_hybrid.generated.js').AppState} AppState */
/** @typedef {import('../ts/app_lifecycle_hybrid.generated.js').VisibilityState} VisibilityState */
/** @typedef {import('../ts/app_lifecycle_hybrid.generated.js').PageTransitionKind} PageTransitionKind */
/** @typedef {import('../ts/app_lifecycle_hybrid.generated.js').LifecycleCapabilities} LifecycleCapabilities */
/** @typedef {import('../ts/app_lifecycle_hybrid.generated.js').LifecycleSnapshot} LifecycleSnapshot */

const APP_ACTIVE = /** @type {AppState} */ (1);
const APP_INACTIVE = /** @type {AppState} */ (2);
const APP_BACKGROUND = /** @type {AppState} */ (3);
const APP_SUSPENDED = /** @type {AppState} */ (4);
const APP_DETACHED = /** @type {AppState} */ (5);
const VIS_VISIBLE = /** @type {VisibilityState} */ (1);
const VIS_HIDDEN = /** @type {VisibilityState} */ (2);
const PAGE_SHOW = /** @type {PageTransitionKind} */ (1);
const PAGE_HIDE = /** @type {PageTransitionKind} */ (2);

/** @type {import('../ts/app_lifecycle_hybrid.generated.js').CreateAppLifecycleHost} */
export const createAppLifecycleHost = (events) => {
  const win = /** @type {any} */ (globalThis.window ?? globalThis);
  const doc = /** @type {any} */ (globalThis.document);

  /** @type {Map<bigint, string>} */
  const guards = new Map();
  let nextGuardId = 1n;
  let beforeUnloadAttached = false;
  let hasFocus = typeof doc?.hasFocus === 'function' ? Boolean(doc.hasFocus()) : true;
  let persisted = false;
  let frozen = false;
  let detached = false;

  /** @type {LifecycleCapabilities} */
  const capabilities = Object.freeze({
    supportsVisibility: Boolean(doc),
    supportsPageTransition: Boolean(win?.addEventListener),
    supportsBeforeUnload: Boolean(win?.addEventListener),
    supportsBackgroundTasks: false,
    supportsBfcache: Boolean(win?.addEventListener),
    reserved0: 0,
    reserved1: 0,
    reserved2: 0,
  });

  /** @returns {LifecycleSnapshot} */
  function buildSnapshot() {
    const hidden = doc?.visibilityState === 'hidden';
    /** @type {AppState} */
    let state = APP_ACTIVE;
    if (detached) state = APP_DETACHED;
    else if (frozen) state = APP_SUSPENDED;
    else if (hidden) state = APP_BACKGROUND;
    else if (!hasFocus) state = APP_INACTIVE;
    const count = guards.size;
    return Object.freeze({
      state,
      visibility: hidden || frozen || detached ? VIS_HIDDEN : VIS_VISIBLE,
      persisted,
      hasUnloadGuard: count > 0,
      activeGuardCount: count,
    });
  }

  let current = buildSnapshot();
  events.stateChanged(current);

  function publishIfChanged() {
    const next = buildSnapshot();
    if (
      next.state === current.state &&
      next.visibility === current.visibility &&
      next.persisted === current.persisted &&
      next.hasUnloadGuard === current.hasUnloadGuard &&
      next.activeGuardCount === current.activeGuardCount
    ) {
      return;
    }
    current = next;
    events.stateChanged(current);
  }

  /** @param {any} ev */
  const onBeforeUnload = (ev) => {
    if (guards.size === 0) return;
    ev.preventDefault?.();
    // HTML spec requires assigning returnValue to trigger the browser confirmation dialog.
    ev.returnValue = '';
  };

  function syncBeforeUnloadListener() {
    if (!win?.addEventListener) return;
    if (guards.size > 0 && !beforeUnloadAttached) {
      win.addEventListener('beforeunload', onBeforeUnload);
      beforeUnloadAttached = true;
    } else if (guards.size === 0 && beforeUnloadAttached) {
      win.removeEventListener('beforeunload', onBeforeUnload);
      beforeUnloadAttached = false;
    }
  }

  const onVisibilityChange = () => {
    if (doc?.visibilityState !== 'hidden') {
      frozen = false;
      detached = false;
    }
    publishIfChanged();
  };

  const onFocus = () => {
    hasFocus = true;
    frozen = false;
    detached = false;
    publishIfChanged();
  };

  const onBlur = () => {
    hasFocus = false;
    publishIfChanged();
  };

  /** @param {any} ev */
  const onPageShow = (ev) => {
    persisted = Boolean(ev?.persisted);
    frozen = false;
    detached = false;
    events.pageTransition(
      Object.freeze({
        kind: PAGE_SHOW,
        persisted,
        reserved0: 0,
        reserved1: 0,
      }),
    );
    publishIfChanged();
  };

  /** @param {any} ev */
  const onPageHide = (ev) => {
    persisted = Boolean(ev?.persisted);
    frozen = persisted;
    detached = !persisted;
    events.pageTransition(
      Object.freeze({
        kind: PAGE_HIDE,
        persisted,
        reserved0: 0,
        reserved1: 0,
      }),
    );
    publishIfChanged();
  };

  const onFreeze = () => {
    frozen = true;
    publishIfChanged();
  };

  const onResume = () => {
    frozen = false;
    detached = false;
    publishIfChanged();
  };

  doc?.addEventListener?.('visibilitychange', onVisibilityChange);
  doc?.addEventListener?.('freeze', onFreeze);
  doc?.addEventListener?.('resume', onResume);
  win?.addEventListener?.('focus', onFocus);
  win?.addEventListener?.('blur', onBlur);
  win?.addEventListener?.('pageshow', onPageShow);
  win?.addEventListener?.('pagehide', onPageHide);

  return {
    capabilities: () => capabilities,
    state: () => current,
    registerUnloadGuard: (reason) => {
      const id = nextGuardId++;
      guards.set(id, String(reason ?? ''));
      syncBeforeUnloadListener();
      publishIfChanged();
      return id;
    },
    unregisterUnloadGuard: (guardId) => {
      const key = typeof guardId === 'bigint' ? guardId : BigInt(guardId);
      const removed = guards.delete(key);
      if (removed) {
        syncBeforeUnloadListener();
        publishIfChanged();
      }
      return removed;
    },
    // Web has no native BGTaskScheduler/WorkManager equivalent; clean capability-reported no-op.
    scheduleBackgroundTask: () => false,
    cancelBackgroundTask: () => false,
    cancelAllBackgroundTasks: () => {},
    completeBackgroundTask: () => {},
    dispose() {
      doc?.removeEventListener?.('visibilitychange', onVisibilityChange);
      doc?.removeEventListener?.('freeze', onFreeze);
      doc?.removeEventListener?.('resume', onResume);
      win?.removeEventListener?.('focus', onFocus);
      win?.removeEventListener?.('blur', onBlur);
      win?.removeEventListener?.('pageshow', onPageShow);
      win?.removeEventListener?.('pagehide', onPageHide);
      guards.clear();
      syncBeforeUnloadListener();
    },
  };
};
