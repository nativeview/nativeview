//! Host-side `WebAssembly.RuntimeError` trap-recovery wrapper injected around WASM exports and
//! installed as a pure-JS `globalThis` `"error"` / `"unhandledrejection"` trap listener when
//! `JsBundleOptions::wasm_trap_guard` is enabled.
//!
//! Under `wasm32` `panic = "abort"`, a Rust panic or WASM trap raises `WebAssembly.RuntimeError`
//! across the JS/WASM boundary and leaves the WASM instance poisoned. Wrapping exports and
//! installing pure-JS global trap listeners (with zero WASM re-entry) guarantees that:
//! 1. Both boot-time AND post-boot traps (DOM events, `rAF`, timers, `ResizeObserver`, promises,
//!    and named exports) deliver `{ kind: "wasm_trap", message, location, stack, fatal: true }`
//!    to `globalThis.__nvOnCrash`.
//! 2. An optional host callback (`document.__nvHost.onWasmTrap` / `globalThis.__nvHost.onWasmTrap`)
//!    can inspect or handle recovery (returning `true` suppresses the rethrow / default event).
//! 3. Otherwise, an optional DOM fallback (`<template data-nv-crash-fallback>` or hidden
//!    `[data-nv-crash-fallback]`) is revealed ONCE using `textContent` (never `innerHTML`) so
//!    subsequent queued traps after an abort never re-clone `<template>` or wipe fallback state.
//! 4. Re-entrancy inside crash hooks is strictly guarded so throwing hooks never loop.

/// Returns the self-contained ES module helper defining `__nv_wrap_wasm_trap(fn)` and installing
/// pure-JS `globalThis` `"error"` / `"unhandledrejection"` trap listeners on module boot.
#[must_use]
pub fn render_wasm_trap_guard_js() -> &'static str {
    r#"const __nv_wrap_wasm_trap = (() => {
  let __nvInTrap = false;
  let __nvFallbackRevealed = false;
  const __nvIsWasmTrap = (err) => {
    if (!err || typeof err !== "object") return false;
    if (typeof WebAssembly === "object" && typeof WebAssembly.RuntimeError === "function") {
      if (err instanceof WebAssembly.RuntimeError) return true;
      return !(err instanceof Error) && err.name === "RuntimeError";
    }
    return err.name === "RuntimeError";
  };
  const __nvRevealDomFallback = (report) => {
    if (__nvFallbackRevealed || typeof document === "undefined") return;
    __nvFallbackRevealed = true;
    try {
      const rootEl = document.documentElement;
      if (rootEl && typeof rootEl.setAttribute === "function") {
        rootEl.setAttribute("data-nv-crashed", "1");
      }
      const fb = typeof document.querySelector === "function"
        ? document.querySelector("[data-nv-crash-fallback]")
        : null;
      if (!fb) return;
      let target = fb;
      if (fb.tagName === "TEMPLATE" && fb.content && typeof fb.content.cloneNode === "function") {
        const clone = fb.content.cloneNode(true);
        const mount = (typeof document.getElementById === "function" && document.getElementById("nv-root")) || document.body;
        if (mount && typeof mount.replaceChildren === "function") {
          mount.replaceChildren(clone);
          target = mount;
        } else if (mount && typeof mount.appendChild === "function") {
          mount.textContent = "";
          mount.appendChild(clone);
          target = mount;
        }
      } else {
        fb.hidden = false;
        if (typeof fb.removeAttribute === "function") fb.removeAttribute("hidden");
        if (fb.style && fb.style.display === "none") fb.style.display = "";
      }
      const msgEl = typeof target.querySelector === "function"
        ? target.querySelector("[data-nv-crash-message]")
        : null;
      if (msgEl) msgEl.textContent = report.message;
    } catch (_) {}
  };
  const __nvHandleTrap = (err) => {
    if (!__nvIsWasmTrap(err)) return false;
    if (__nvInTrap) return false;
    __nvInTrap = true;
    try {
      const report = {
        kind: "wasm_trap",
        message: (err && typeof err.message === "string" && err.message) ? err.message : String(err),
        location: null,
        stack: (err && typeof err.stack === "string") ? err.stack : null,
        fatal: true,
      };
      const onCrash = typeof globalThis !== "undefined" ? globalThis.__nvOnCrash : undefined;
      if (typeof onCrash === "function") {
        try { onCrash(report); } catch (_) {}
      }
      const docHost = typeof document !== "undefined" ? document.__nvHost : undefined;
      const gHost = typeof globalThis !== "undefined" ? globalThis.__nvHost : undefined;
      const trapHandler =
        (docHost && typeof docHost.onWasmTrap === "function" ? docHost.onWasmTrap : null) ||
        (gHost && typeof gHost.onWasmTrap === "function" ? gHost.onWasmTrap : null);
      let handled = false;
      if (trapHandler) {
        try { handled = trapHandler(err, report) === true; } catch (_) {}
      }
      if (!handled) {
        __nvRevealDomFallback(report);
      }
      return handled;
    } finally {
      __nvInTrap = false;
    }
  };
  if (typeof globalThis !== "undefined" && typeof globalThis.addEventListener === "function" && !globalThis.__nvWasmTrapListenersInstalled) {
    globalThis.__nvWasmTrapListenersInstalled = true;
    globalThis.addEventListener("error", (ev) => {
      const err = ev && ev.error;
      if (__nvIsWasmTrap(err) && __nvHandleTrap(err) && typeof ev.preventDefault === "function") {
        ev.preventDefault();
      }
    });
    globalThis.addEventListener("unhandledrejection", (ev) => {
      const reason = ev && ev.reason;
      if (__nvIsWasmTrap(reason) && __nvHandleTrap(reason) && typeof ev.preventDefault === "function") {
        ev.preventDefault();
      }
    });
  }
  return (fn) => {
    if (typeof fn !== "function") return fn;
    const protoDesc = Object.getOwnPropertyDescriptor(fn, "prototype");
    if (protoDesc && protoDesc.writable === false) return fn;
    return function (...args) {
      let res;
      try {
        res = fn.apply(this, args);
      } catch (err) {
        if (__nvHandleTrap(err)) return undefined;
        throw err;
      }
      if (res && typeof res.then === "function") {
        return res.then(undefined, (err) => {
          if (__nvHandleTrap(err)) return undefined;
          throw err;
        });
      }
      return res;
    };
  };
})();
"#
}
