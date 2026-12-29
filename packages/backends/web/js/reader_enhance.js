// Progressive reader enhancements: full-bleed scrollable/expandable tables (`[data-nv-bleed-table]`)
// and anchored top-layer footnote popovers (`[data-nv-fn-ref]` + `[data-nv-fn-item]`).
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default () => {
  const win = window;
  const doc = document;
  if (win.nvReaderEnhanceInit) return;
  win.nvReaderEnhanceInit = 1;

  let fnPop = null;
  let activeTrigger = null;
  let pinned = false;
  let closeTimer = 0;
  let restoreFocusOnClose = false;

  const ensurePopover = () => {
    if (fnPop && fnPop.isConnected) return fnPop;
    fnPop = doc.createElement("div");
    fnPop.className = "nv-fn-popover";
    fnPop.setAttribute("data-nv-fn-popover", "");
    fnPop.setAttribute("popover", "auto");
    fnPop.setAttribute("role", "dialog");
    fnPop.setAttribute("aria-modal", "false");
    fnPop.addEventListener("pointerenter", () => {
      if (closeTimer) {
        clearTimeout(closeTimer);
        closeTimer = 0;
      }
    });
    fnPop.addEventListener("pointerleave", () => {
      if (!pinned) scheduleClose();
    });
    fnPop.addEventListener("toggle", (ev) => {
      if (ev.newState === "closed") {
        const prev = activeTrigger;
        if (prev) prev.setAttribute("aria-expanded", "false");
        const shouldRestore = restoreFocusOnClose;
        activeTrigger = null;
        pinned = false;
        restoreFocusOnClose = false;
        if (shouldRestore && prev && prev.isConnected) prev.focus({ preventScroll: true });
      }
    });
    doc.body.appendChild(fnPop);
    return fnPop;
  };

  const scheduleClose = () => {
    if (closeTimer) clearTimeout(closeTimer);
    closeTimer = setTimeout(() => {
      closeTimer = 0;
      if (!pinned && fnPop && fnPop.matches(":popover-open")) {
        try {
          fnPop.hidePopover();
        } catch {}
      }
    }, 180);
  };

  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

  const positionPopover = (trigger, pop) => {
    const tr = trigger.getBoundingClientRect();
    const pr = pop.getBoundingClientRect();
    const vw = win.innerWidth;
    const vh = win.innerHeight;
    const pad = 12;
    const gap = 8;
    const left = clamp(tr.left + tr.width / 2 - pr.width / 2, pad, Math.max(pad, vw - pr.width - pad));
    let top = tr.bottom + gap;
    if (top + pr.height > vh - pad) {
      const above = tr.top - gap - pr.height;
      top = above >= pad ? above : clamp(top, pad, Math.max(pad, vh - pr.height - pad));
    }
    pop.style.left = Math.round(left) + "px";
    pop.style.top = Math.round(top) + "px";
  };

  const findFootnoteItem = (id) =>
    doc.querySelector(`[data-nv-fn-item="${CSS.escape(id)}"]`) || doc.getElementById("fn-" + id);

  const openFootnote = (trigger, pin) => {
    const id = (trigger.getAttribute("data-nv-fn-ref") || "").trim();
    if (!id) return false;
    const item = findFootnoteItem(id);
    if (!item) return false;
    if (closeTimer) {
      clearTimeout(closeTimer);
      closeTimer = 0;
    }
    const pop = ensurePopover();
    if (activeTrigger && activeTrigger !== trigger) activeTrigger.setAttribute("aria-expanded", "false");
    activeTrigger = trigger;
    pinned = pin;
    trigger.setAttribute("aria-expanded", "true");
    pop.setAttribute("aria-label", trigger.getAttribute("aria-label") || trigger.textContent.trim());

    const body = doc.createElement("div");
    body.className = "nv-fn-popover-body";
    const clone = item.cloneNode(true);
    for (const back of clone.querySelectorAll("[data-nv-fn-backref]")) back.remove();
    body.append(...clone.childNodes);

    const foot = doc.createElement("div");
    foot.className = "nv-fn-popover-foot";
    const jump = doc.createElement("a");
    jump.className = "nv-fn-popover-jump";
    jump.href = "#" + (item.id || "fn-" + id);
    const label =
      trigger.getAttribute("data-nv-fn-jump-label") ||
      item.getAttribute("data-nv-fn-jump-label") ||
      item.closest("[data-nv-fn-jump-label]")?.getAttribute("data-nv-fn-jump-label") ||
      "\u2193 Jump to note";
    jump.textContent = label;
    jump.addEventListener("click", () => {
      restoreFocusOnClose = false;
      try {
        pop.hidePopover();
      } catch {}
    });
    foot.appendChild(jump);

    pop.replaceChildren(body, foot);
    pop.style.left = "0px";
    pop.style.top = "0px";
    try {
      if (!pop.matches(":popover-open")) pop.showPopover();
    } catch {
      return false;
    }
    positionPopover(trigger, pop);
    return true;
  };

  const openTableDialog = (wrap, trigger) => {
    const table = wrap.querySelector("table");
    if (!table) return;
    const dlg = doc.createElement("dialog");
    dlg.className = "nv-bleed-dialog";
    dlg.setAttribute("aria-labelledby", "nv-bleed-dialog-title");
    const titleText =
      wrap.getAttribute("data-nv-bleed-title") ||
      table.querySelector("caption")?.textContent?.trim() ||
      "Table";

    const hdr = doc.createElement("div");
    hdr.className = "nv-bleed-dialog-hdr";
    const heading = doc.createElement("span");
    heading.className = "nv-bleed-dialog-title";
    heading.id = "nv-bleed-dialog-title";
    heading.textContent = titleText;
    const closeBtn = doc.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "nv-bleed-dialog-close";
    closeBtn.setAttribute("aria-label", wrap.getAttribute("data-nv-bleed-close-label") || "Close");
    closeBtn.textContent = "\u00d7";
    closeBtn.addEventListener("click", () => dlg.close());
    hdr.append(heading, closeBtn);

    const body = doc.createElement("div");
    body.className = "nv-bleed-dialog-body";
    if (wrap.hasAttribute("data-nv-sticky-first-col")) body.setAttribute("data-nv-sticky-first-col", "");
    body.appendChild(table.cloneNode(true));

    dlg.append(hdr, body);
    dlg.addEventListener("click", (ev) => {
      if (ev.target !== dlg) return;
      const r = dlg.getBoundingClientRect();
      if (ev.clientX < r.left || ev.clientX > r.right || ev.clientY < r.top || ev.clientY > r.bottom) {
        dlg.close();
      }
    });
    dlg.addEventListener("close", () => {
      dlg.remove();
      if (trigger && trigger.isConnected) trigger.focus({ preventScroll: true });
    });
    doc.body.appendChild(dlg);
    dlg.showModal();
    closeBtn.focus({ preventScroll: true });
  };

  const enhanceTable = (wrap) => {
    if (wrap.dataset.nvEnhanced === "1") return;
    wrap.dataset.nvEnhanced = "1";
    const scroller = wrap.querySelector("[data-nv-bleed-scroll]") || wrap;
    const sync = () => {
      if (win.innerWidth >= 1024 && wrap.parentElement) {
        const pr = wrap.parentElement.getBoundingClientRect();
        const avail = Math.max(pr.width, Math.min(1200, win.innerWidth - pr.left - 32));
        wrap.style.setProperty("--nv-bleed-max", Math.round(avail) + "px");
      } else {
        wrap.style.removeProperty("--nv-bleed-max");
      }
      const max = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
      const sl = Math.abs(scroller.scrollLeft);
      wrap.setAttribute("data-nv-scroll-left", sl > 2 ? "1" : "0");
      wrap.setAttribute("data-nv-scroll-right", max - sl > 2 ? "1" : "0");
    };
    scroller.addEventListener("scroll", sync, { passive: true });
    if (typeof ResizeObserver === "function") {
      const ro = new ResizeObserver(sync);
      ro.observe(scroller);
      const tbl = wrap.querySelector("table");
      if (tbl) ro.observe(tbl);
    }
    sync();
    const expandBtn = wrap.querySelector("[data-nv-bleed-expand]");
    if (expandBtn) {
      expandBtn.addEventListener("click", (ev) => {
        ev.preventDefault();
        openTableDialog(wrap, expandBtn);
      });
    }
  };

  const enhanceAll = () => {
    for (const wrap of doc.querySelectorAll("[data-nv-bleed-table]")) enhanceTable(wrap);
    for (const ref of doc.querySelectorAll("[data-nv-fn-ref]")) {
      if (ref.dataset.nvEnhanced === "1") continue;
      ref.dataset.nvEnhanced = "1";
      ref.setAttribute("aria-haspopup", "dialog");
      if (!ref.hasAttribute("aria-expanded")) ref.setAttribute("aria-expanded", "false");
    }
  };

  doc.addEventListener(
    "pointerenter",
    (ev) => {
      if (ev.pointerType === "touch") return;
      const ref = ev.target instanceof Element ? ev.target.closest("[data-nv-fn-ref]") : null;
      if (!ref) return;
      if (activeTrigger === ref && pinned && fnPop?.matches(":popover-open")) return;
      openFootnote(ref, false);
    },
    true,
  );

  doc.addEventListener(
    "pointerleave",
    (ev) => {
      if (ev.pointerType === "touch") return;
      const ref = ev.target instanceof Element ? ev.target.closest("[data-nv-fn-ref]") : null;
      if (ref && ref === activeTrigger && !pinned) scheduleClose();
    },
    true,
  );

  doc.addEventListener("click", (ev) => {
    if (ev.defaultPrevented || ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey || ev.altKey)
      return;
    const ref = ev.target instanceof Element ? ev.target.closest("[data-nv-fn-ref]") : null;
    if (!ref) return;
    if (activeTrigger === ref && pinned && fnPop?.matches(":popover-open")) {
      ev.preventDefault();
      restoreFocusOnClose = false;
      fnPop.hidePopover();
      return;
    }
    // Where the note cannot open, the link leads to it.
    if (openFootnote(ref, true)) ev.preventDefault();
  });

  doc.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && fnPop && fnPop.matches(":popover-open")) {
      restoreFocusOnClose = true;
      return;
    }
    if (ev.key === "Enter" || ev.key === " ") {
      const ref = ev.target instanceof Element ? ev.target.closest("[data-nv-fn-ref]") : null;
      if (ref && openFootnote(ref, true)) ev.preventDefault();
    }
  });

  win.addEventListener("resize", () => {
    if (activeTrigger && fnPop && fnPop.matches(":popover-open")) {
      positionPopover(activeTrigger, fnPop);
    }
    for (const wrap of doc.querySelectorAll("[data-nv-bleed-table]")) {
      const sc = wrap.querySelector("[data-nv-bleed-scroll]") || wrap;
      const max = Math.max(0, sc.scrollWidth - sc.clientWidth);
      const sl = Math.abs(sc.scrollLeft);
      wrap.setAttribute("data-nv-scroll-left", sl > 2 ? "1" : "0");
      wrap.setAttribute("data-nv-scroll-right", max - sl > 2 ? "1" : "0");
    }
  });

  win.addEventListener("nv:navigate", enhanceAll);
  if (doc.readyState === "loading") doc.addEventListener("DOMContentLoaded", enhanceAll, { once: true });
  else enhanceAll();
};
