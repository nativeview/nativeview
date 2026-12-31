// Pre-hydration event capture and JS-SPA navigation fallback for a page root mount.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default (mountId, escapeKey) => {
  const win = window;
  const doc = document;
  const loc = location;
  const root = doc.documentElement;
  const rootDs = root.dataset;
  const host = (doc.__nvHost ??= {});
  const byId = (d, id) => d.getElementById(id);
  const mountEl = byId(doc, mountId);
  if (!mountEl) return;

  const earlyLinkTaps = doc.currentScript?.dataset.nvEarlyLinkTaps != null;
  const queue = [];
  let drained = false;
  let pendingNav = null;
  let activeVt = null;
  const navRegistry = (host.nav ??= {});

  const pathSearchOf = (u = loc) => u.pathname + u.search;
  const linkOf = (el) => el?.closest("a[href]");
  const attr = (el, k) => el?.getAttribute(k)?.trim();
  let currentUrl = pathSearchOf();

  const eventElement = (ev) => {
    const raw = ev.composedPath?.()[0] ?? ev.target;
    return !raw ? null : "closest" in raw ? raw : raw.parentElement;
  };

  const resolveNodeId = (el) => {
    const node = el?.closest("[data-nv-id]");
    return node && mountEl.contains(node.getRootNode().host ?? node)
      ? +(node.dataset.nvId ?? 0)
      : 0;
  };

  const enqueue = (ev) =>
    !drained && queue.length < 64 && ((ev.t = Date.now()), queue.push(ev));

  const clearNav = () => {
    pendingNav = null;
    delete navRegistry[mountId];
    delete rootDs.nvNav;
    mountEl.ariaBusy = null;
  };

  const navigate = (targetUrl, pushHistory) => {
    const pathSearch = pathSearchOf(targetUrl);
    if (pendingNav?.path === pathSearch) {
      pendingNav.hash = targetUrl.hash;
      return;
    }

    pendingNav?.c.abort();
    const controller = new AbortController();
    // Superseding a navigation and draining the queue both abort, so an unaborted signal is the
    // one condition for touching the page.
    const { signal } = controller;
    const state = { path: pathSearch, hash: targetUrl.hash, c: controller };
    const fallbackHardNav = () => loc.assign(targetUrl.href);

    rootDs.nvNav = "1";
    mountEl.ariaBusy = "true";
    const navPromise = fetch(targetUrl.href, { signal })
      .then(
        async (res) => {
          if (signal.aborted) return;
          const finalUrl = new URL(res.url, loc.href);
          if (
            !res.ok ||
            !(res.headers.get("content-type") ?? "").includes("text/html") ||
            finalUrl.origin !== loc.origin
          ) {
            return fallbackHardNav();
          }

          const nextDoc = new DOMParser().parseFromString(
            await res.text(),
            "text/html",
          );
          if (signal.aborted) return;
          const nextMount = byId(nextDoc, mountId);
          if (!nextMount) return fallbackHardNav();

          let swapped = false;
          const applySwap = () => {
            if (signal.aborted || swapped) return;
            swapped = true;
            const chSel = "script[data-nv-chunks]";
            const swap = (sel, from, to = from) => {
              from.querySelectorAll(sel).forEach((el) => el.remove());
              to.append(...nextDoc.querySelectorAll(sel));
            };
            swap(
              `style[data-nv-ssr],style[data-nv-ssr-chunk],style[data-nv-docs-appearance],style[data-nv-ssr-variant],meta[name^="nv-"],${chSel}`,
              doc.head,
            );
            const ch = doc.head.querySelector(chSel);
            let nc = [];
            try {
              const raw =
                attr(ch, "data-nv-chunks") ||
                (/_initialChunks\s*=\s*(\[[^\]]*\])/.exec(ch?.textContent || "") || [])[1] ||
                "";
              const p = raw && JSON.parse(raw);
              if (Array.isArray(p)) nc = p;
            } catch {}
            host._initialChunks = nc;
            swap(
              'script[data-nv-state=snapshot],script[type="application/x-nv-query"]',
              doc,
              doc.body,
            );
            mountEl.replaceChildren(...nextMount.childNodes);
            const { lang } = nextDoc.documentElement;
            if (lang) root.lang = lang;
            if (nextDoc.title) doc.title = nextDoc.title;
          };
          if (
            doc.startViewTransition &&
            doc.visibilityState !== "hidden" &&
            !win.matchMedia("(prefers-reduced-motion)").matches
          ) {
            const dir = pushHistory ? "forward" : "back";
            rootDs.nvVtDir = dir;
            let vt;
            try {
              vt = activeVt = doc.startViewTransition(applySwap);
            } catch {
              activeVt = null;
              delete rootDs.nvVtDir;
            }
            if (vt) {
              vt.types?.add(dir);
              const noop = () => {};
              const done = () => activeVt === vt && ((activeVt = null), delete rootDs.nvVtDir);
              vt.ready?.catch(noop);
              vt.finished?.then(done, done);
              await vt.updateCallbackDone?.catch(noop);
              if (!vt.finished) done();
              if (signal.aborted) return;
            }
          }
          applySwap();
          queue.length = 0;
          currentUrl = pathSearchOf(finalUrl);

          const finalHash = state.hash || finalUrl.hash;
          if (pushHistory) history.pushState(null, "", currentUrl + finalHash);
          win.dispatchEvent(
            new CustomEvent("nv:navigate", { detail: { url: currentUrl } }),
          );

          let fragmentId = finalHash.slice(1);
          try {
            fragmentId = decodeURIComponent(fragmentId);
          } catch {}
          const fragmentEl = fragmentId && byId(doc, fragmentId);
          fragmentEl ? fragmentEl.scrollIntoView() : win.scrollTo(0, 0);
        })
      .catch((err) => {
        // `AbortError` without our signal: the user pressed Stop.
        if (!signal.aborted && err?.name !== "AbortError") fallbackHardNav();
      })
      .finally(() => {
        if (pendingNav === state) clearNav();
      });

    pendingNav = state;
    navRegistry[mountId] = navPromise;
  };

  const recordKeyDown = (ev, nodeId, insideMount) => {
    const { key, metaKey, ctrlKey } = ev;
    const mod = metaKey || ctrlKey;
    if (mod || key === escapeKey || (insideMount && key === "Enter")) {
      ev.__n = 1;
      if (mod && /^k$/i.test(key)) ev.preventDefault();
      enqueue({
        k: "k",
        id: nodeId,
        key,
        m: metaKey,
        c: ctrlKey,
        sh: ev.shiftKey,
        a: ev.altKey,
      });
    }
  };

  const onClick = (ev) => {
    const target = eventElement(ev);
    const anchor = linkOf(target);
    const href = attr(anchor, "href");
    const nodeId = resolveNodeId(anchor ?? target);

    const press = () =>
      enqueue({ k: "p", id: nodeId, x: ev.clientX || 0, y: ev.clientY || 0 });
    if (!href || href === "#") {
      if (nodeId) press();
      return;
    }

    const ds = anchor.dataset;
    if (
      ev.button ||
      ev.metaKey ||
      ev.ctrlKey ||
      ev.shiftKey ||
      ev.altKey ||
      anchor.hasAttribute("download") ||
      ds.nvHardNav === "true"
    ) {
      return;
    }

    const linkTarget = attr(anchor, "target");
    if (linkTarget && !/^_self$/i.test(linkTarget)) return;

    let url;
    try {
      url = new URL(href, loc.href);
    } catch {
      return;
    }
    if (url.origin !== loc.origin || !/^https?:$/.test(url.protocol)) return;

    if (!pendingNav && pathSearchOf(url) === currentUrl) {
      if (url.hash && url.hash !== loc.hash) return;
      ev.preventDefault();
      return;
    }

    ev.preventDefault();
    if (earlyLinkTaps && ds.nvPress != null && ds.nvId && nodeId && press()) return;
    navigate(url, true);
  };

  const onMountKeyDown = (ev) => {
    const el = eventElement(ev);
    // Enter on a link produces a click. Only that click belongs in the drain.
    if (ev.key === "Enter" && linkOf(el)) return;
    recordKeyDown(ev, resolveNodeId(el) || 1, true);
  };

  const onWindowKeyDown = (ev) => {
    if (!ev.__n) recordKeyDown(ev, 1, false);
  };

  const onSubmit = (ev) => {
    ev.preventDefault();
    const target = eventElement(ev);
    const control = target?.querySelector("input,textarea,select") ?? target;
    enqueue({ k: "s", id: resolveNodeId(target) || 1, v: control?.value || "" });
  };

  const onChange = (ev) => {
    const dataset = eventElement(ev)?.dataset;
    if (dataset) dataset.nvDirty = "1";
  };

  const onPopState = () => {
    if (!drained && (pendingNav || pathSearchOf() !== currentUrl)) {
      navigate(new URL(loc.href), false);
    }
  };

  const listeners = [
    ["click", onClick],
    ["keydown", onMountKeyDown],
    ["submit", onSubmit],
    ["change", onChange],
    ["keydown", onWindowKeyDown, win],
    ["popstate", onPopState, win],
  ];

  const bind = (m) => {
    for (const [t, f, el = mountEl] of listeners) el[m + "EventListener"](t, f);
  };
  bind("add");

  (host.replay ??= {})[mountId] = () => {
    if (drained) return [];
    drained = true;
    bind("remove");
    pendingNav?.c.abort();
    clearNav();
    return queue.splice(0);
  };
};
