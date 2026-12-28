// Cross-document Web View Transitions direction (`forward` / `back` / `traverse` / `replace` /
// `reload`) and `prefers-reduced-motion: reduce` coordinator for `pageswap` and `pagereveal`.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default () => {
  const win = window;
  const doc = document;
  if (win.__nvVtInit) return;
  win.__nvVtInit = 1;

  const KEY = "__nv_vt_dir";

  const resolveDir = (act) => {
    if (!act) return null;
    const t = act.navigationType;
    if (t === "traverse") {
      const fromIdx = act.from?.index;
      const toIdx = act.entry?.index;
      if (typeof fromIdx === "number" && typeof toIdx === "number" && fromIdx >= 0 && toIdx >= 0) {
        if (toIdx < fromIdx) return "back";
        if (toIdx > fromIdx) return "forward";
      }
      return "traverse";
    }
    if (t === "push") return "forward";
    if (t === "replace" || t === "reload") return t;
    return null;
  };

  const isReducedMotion = () =>
    !!win.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;

  const noop = () => {};
  let activeVt = null;

  const settle = (vt, cleanup) => {
    vt.ready?.catch?.(noop);
    vt.updateCallbackDone?.catch?.(noop);
    vt.finished?.then?.(cleanup, cleanup);
  };

  const applyTransition = (vt, dir) => {
    if (!vt) return;
    activeVt = vt;
    const root = doc.documentElement;
    if (isReducedMotion()) {
      root.dataset.nvVtReduced = "1";
      delete root.dataset.nvVtDir;
      try {
        vt.types?.add?.("reduced-motion");
      } catch {}
      settle(vt, () => {
        if (activeVt !== vt) return;
        activeVt = null;
        delete root.dataset.nvVtReduced;
        delete root.dataset.nvVtDir;
      });
      try {
        vt.skipTransition?.();
      } catch {}
      return;
    }
    delete root.dataset.nvVtReduced;
    root.dataset.nvVtDir = dir;
    try {
      vt.types?.add?.(dir);
    } catch {}
    settle(vt, () => {
      if (activeVt !== vt) return;
      activeVt = null;
      delete root.dataset.nvVtDir;
    });
  };

  win.addEventListener("pageswap", (ev) => {
    const dir = resolveDir(ev.activation) ?? "forward";
    try {
      sessionStorage.setItem(
        KEY,
        JSON.stringify({ d: dir, u: ev.activation?.entry?.url ?? "", t: Date.now() }),
      );
    } catch {}
    applyTransition(ev.viewTransition, dir);
  });

  win.addEventListener("pagereveal", (ev) => {
    let dir = resolveDir(win.navigation?.activation);
    if (!dir) {
      try {
        const raw = sessionStorage.getItem(KEY);
        if (raw) {
          sessionStorage.removeItem(KEY);
          const parsed = JSON.parse(raw);
          if (
            parsed &&
            typeof parsed.d === "string" &&
            Date.now() - (parsed.t ?? 0) < 5000 &&
            (!parsed.u || parsed.u === location.href)
          ) {
            dir = parsed.d;
          }
        }
      } catch {}
    } else {
      try {
        sessionStorage.removeItem(KEY);
      } catch {}
    }
    applyTransition(ev.viewTransition, dir ?? "forward");
  });
};
