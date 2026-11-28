//! Browser `wasm32` `wasm-bindgen` bindings & re-entrant-safe [`ReentrantSlotSlab`] for
//! `nve-system-env-web` (`matchMedia`, re-arming DPR queries, and `languagechange` listeners).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use nve_abi::SERVICE_SYSTEM_ENV;
use nve_host_services::{CompletionSink, ReentrantSlotSlab};
use nve_system_env::{encode_locale_changed_event, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::{query_live_locale, query_live_theme, SystemEnvSlabCounts, WebSystemEnv};

#[wasm_bindgen(inline_js = "
const QUERIES = [
  '(prefers-color-scheme: dark)',
  '(prefers-contrast: more)',
  '(prefers-reduced-motion: reduce)',
  '(prefers-reduced-transparency: reduce)',
];
const watchers = new Map();
let dprMqlFires = 0;

export function nve_web_sysenv_media_flags() {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return 0;
  let bits = 0;
  for (let i = 0; i < QUERIES.length; i++) {
    try { if (window.matchMedia(QUERIES[i]).matches) bits |= (1 << i); } catch (_) {}
  }
  return bits;
}

export function nve_web_sysenv_dpr() {
  if (typeof window === 'undefined') return 1.0;
  const d = Number(window.devicePixelRatio);
  return Number.isFinite(d) && d > 0 ? d : 1.0;
}

export function nve_web_sysenv_lang() {
  try {
    if (typeof navigator !== 'undefined' && typeof navigator.language === 'string' && navigator.language) {
      return navigator.language;
    }
  } catch (_) {}
  return 'en-US';
}

export function nve_web_sysenv_tz() {
  try {
    if (typeof Intl !== 'undefined' && Intl.DateTimeFormat) {
      const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
      if (typeof tz === 'string') return tz;
    }
  } catch (_) {}
  return 'UTC';
}

export function nve_web_sysenv_hour24() {
  try {
    if (typeof Intl !== 'undefined' && Intl.DateTimeFormat) {
      const opts = Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions();
      return opts.hourCycle === 'h23' || opts.hourCycle === 'h24' || opts.hour12 === false;
    }
  } catch (_) {}
  return false;
}

export function nve_web_sysenv_watch(id, onTheme, onLocale) {
  if (typeof window === 'undefined') return;
  const entry = {
    disposed: false,
    mqls: [],
    dprMql: null,
    lastDpr: nve_web_sysenv_dpr(),
    onThemeHandler: null,
    onDprMqlChange: null,
    onResize: null,
    onLang: null,
  };
  const onThemeHandler = () => {
    if (entry.disposed) return;
    try { onTheme(); } catch (_) {}
  };
  entry.onThemeHandler = onThemeHandler;
  const armDpr = () => {
    if (entry.dprMql && entry.onDprMqlChange) {
      try { entry.dprMql.removeEventListener('change', entry.onDprMqlChange); } catch (_) {}
      entry.dprMql = null;
    }
    if (entry.disposed || typeof window.matchMedia !== 'function') return;
    const dpr = nve_web_sysenv_dpr();
    entry.lastDpr = dpr;
    try {
      const mql = window.matchMedia(`(resolution: ${dpr}dppx)`);
      if (typeof mql.addEventListener === 'function') {
        mql.addEventListener('change', onDprMqlChange);
        entry.dprMql = mql;
      }
    } catch (_) {}
  };
  const handleDprTransition = () => {
    if (entry.disposed) return;
    armDpr();
    try { onTheme(); } catch (_) {}
  };
  const onDprMqlChange = () => {
    if (entry.disposed) return;
    dprMqlFires += 1;
    handleDprTransition();
  };
  entry.onDprMqlChange = onDprMqlChange;
  if (typeof window.matchMedia === 'function') {
    for (let i = 0; i < QUERIES.length; i++) {
      try {
        const mql = window.matchMedia(QUERIES[i]);
        if (typeof mql.addEventListener === 'function') {
          mql.addEventListener('change', onThemeHandler);
          entry.mqls.push(mql);
        }
      } catch (_) {}
    }
    armDpr();
  }
  const onResize = () => {
    if (entry.disposed) return;
    const dpr = nve_web_sysenv_dpr();
    if (dpr !== entry.lastDpr) {
      handleDprTransition();
    }
  };
  entry.onResize = onResize;
  const onLang = () => {
    if (entry.disposed) return;
    try { onLocale(); } catch (_) {}
  };
  entry.onLang = onLang;
  if (typeof window.addEventListener === 'function') {
    window.addEventListener('resize', onResize);
    window.addEventListener('languagechange', onLang);
  }
  watchers.set(id, entry);
}

export function nve_web_sysenv_unwatch(id) {
  const entry = watchers.get(id);
  if (!entry) return;
  entry.disposed = true;
  watchers.delete(id);
  for (let i = 0; i < entry.mqls.length; i++) {
    try { entry.mqls[i].removeEventListener('change', entry.onThemeHandler); } catch (_) {}
  }
  if (entry.dprMql && entry.onDprMqlChange) {
    try { entry.dprMql.removeEventListener('change', entry.onDprMqlChange); } catch (_) {}
    entry.dprMql = null;
  }
  if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
    if (entry.onResize) {
      try { window.removeEventListener('resize', entry.onResize); } catch (_) {}
    }
    if (entry.onLang) {
      try { window.removeEventListener('languagechange', entry.onLang); } catch (_) {}
    }
  }
}

export function nve_web_sysenv_watcher_count() {
  return watchers.size;
}

export function nve_web_sysenv_dpr_mql_fires() {
  return dprMqlFires;
}

export function nve_web_sysenv_schedule_reap(cb) {
  const run = () => { try { cb(); } catch (_) {} };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    Promise.resolve().then(run);
  }
}
")]
extern "C" {
    fn nve_web_sysenv_media_flags() -> u32;
    fn nve_web_sysenv_dpr() -> f32;
    fn nve_web_sysenv_lang() -> String;
    fn nve_web_sysenv_tz() -> String;
    fn nve_web_sysenv_hour24() -> bool;
    fn nve_web_sysenv_watch(id: f64, on_theme: &JsValue, on_locale: &JsValue);
    fn nve_web_sysenv_unwatch(id: f64);
    fn nve_web_sysenv_watcher_count() -> u32;
    fn nve_web_sysenv_dpr_mql_fires() -> u32;
    fn nve_web_sysenv_schedule_reap(cb: &JsValue);
}

type WatchClosure = Closure<dyn FnMut()>;

struct WatcherSlot {
    _on_theme: WatchClosure,
    _on_locale: WatchClosure,
}

thread_local! {
    static WATCHER_SLAB: RefCell<ReentrantSlotSlab<u64, WatcherSlot>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
    static REAP_SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static REAP_CLOSURE: Closure<dyn FnMut()> = Closure::new(|| {
        REAP_SCHEDULED.with(|f| f.set(false));
        reap_deferred();
    });
}

fn schedule_deferred_reap() {
    if REAP_SCHEDULED.with(|f| f.replace(true)) {
        return;
    }
    REAP_CLOSURE.with(|cb| nve_web_sysenv_schedule_reap(cb.as_ref()));
}

struct ActiveWatcherGuard(u64);

impl Drop for ActiveWatcherGuard {
    fn drop(&mut self) {
        let needs_reap = WATCHER_SLAB.with(|slab| slab.borrow_mut().leave(self.0, false));
        if needs_reap {
            schedule_deferred_reap();
        }
    }
}

pub(crate) fn query_media_flags() -> u32 {
    nve_web_sysenv_media_flags()
}

pub(crate) fn query_dpr() -> f32 {
    nve_web_sysenv_dpr()
}

pub(crate) fn query_language() -> String {
    nve_web_sysenv_lang()
}

pub(crate) fn query_timezone() -> String {
    nve_web_sysenv_tz()
}

pub(crate) fn query_uses_24h() -> bool {
    nve_web_sysenv_hour24()
}

pub(crate) fn debug_dpr_mql_fire_count() -> u32 {
    nve_web_sysenv_dpr_mql_fires()
}

pub(crate) fn reap_deferred() {
    let evicted = WATCHER_SLAB.with(|slab| slab.borrow_mut().reap_deferred());
    drop(evicted);
}

pub(crate) fn install_watcher(id: u64, env: Arc<WebSystemEnv>, sink: CompletionSink) {
    reap_deferred();
    let env_theme = Arc::clone(&env);
    let sink_theme = sink.clone();
    let on_theme = Closure::<dyn FnMut()>::new(move || {
        WATCHER_SLAB.with(|slab| slab.borrow_mut().enter(id));
        let _guard = ActiveWatcherGuard(id);
        let next = query_live_theme();
        env_theme.set_theme(next);
        sink_theme.push_event(
            SERVICE_SYSTEM_ENV,
            EVENT_THEME_CHANGED,
            next.to_repr_c_bytes().to_vec(),
        );
    });
    let on_locale = Closure::<dyn FnMut()>::new(move || {
        WATCHER_SLAB.with(|slab| slab.borrow_mut().enter(id));
        let _guard = ActiveWatcherGuard(id);
        let next = query_live_locale();
        env.set_locale(next.clone());
        if let Ok(payload) = encode_locale_changed_event(&next) {
            sink.push_event(SERVICE_SYSTEM_ENV, EVENT_LOCALE_CHANGED, payload);
        }
    });
    nve_web_sysenv_watch(id as f64, on_theme.as_ref(), on_locale.as_ref());
    let evicted = WATCHER_SLAB.with(|slab| {
        slab.borrow_mut().insert(
            id,
            WatcherSlot {
                _on_theme: on_theme,
                _on_locale: on_locale,
            },
        )
    });
    drop(evicted);
}

pub(crate) fn uninstall_watcher(id: u64) {
    nve_web_sysenv_unwatch(id as f64);
    let evicted = WATCHER_SLAB.with(|slab| slab.borrow_mut().remove_or_defer(id));
    drop(evicted);
}

pub(crate) fn debug_slab_counts() -> SystemEnvSlabCounts {
    SystemEnvSlabCounts {
        rust_watchers: WATCHER_SLAB.with(|slab| slab.borrow().len()),
        js_watchers: nve_web_sysenv_watcher_count() as usize,
    }
}
