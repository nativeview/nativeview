// Pre-hydration event capture and JS-SPA navigation fallback for a page root mount.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default (mountId, escapeKey) => {
  const win = window;
  const doc = document;
  const loc = location;
  const host = (doc.__nvHost ??= {});
  const mountEl = doc.getElementById(mountId);
  if (!mountEl) return;

  const queue = [];
  let drained = false;
  let pendingNav = null;
  const navRegistry = (host.nav ??= {});

  const currentPathSearch = () => loc.pathname + loc.search;
  let currentUrl = currentPathSearch();

  const eventElement = (ev) => {
    const raw = ev.composedPath?.()[0] ?? ev.target;
    if (!raw) return null;
    return "closest" in raw ? raw : raw.parentElement;
  };

  const resolveNodeId = (el) => {
    const node = el?.closest("[data-nv-id]");
    if (!node) return 0;
    const root = node.getRootNode();
    const owned = mountEl.contains(
      "host" in root && root.host ? root.host : node,
    );
    return owned ? +(node.dataset.nvId ?? 0) : 0;
  };

  const enqueue = (ev) => {
    if (!drained && queue.length < 64) {
      queue.push({ ...ev, t: Date.now() });
    }
  };

  const swapMatchingNodes = (nextDoc, removeFrom, appendTo, selector) => {
    removeFrom.querySelectorAll(selector).forEach((el) => el.remove());
    appendTo.append(...nextDoc.querySelectorAll(selector));
  };

  const setPendingState = (active) => {
    const rootDataset = doc.documentElement.dataset;
    if (active) {
      rootDataset.nvNav = "1";
      mountEl.setAttribute("aria-busy", "true");
    } else {
      delete rootDataset.nvNav;
      mountEl.removeAttribute("aria-busy");
    }
  };

  const navigate = (targetUrl, pushHistory) => {
    const pathSearch = targetUrl.pathname + targetUrl.search;
    if (pendingNav && pendingNav.pathSearch === pathSearch) {
      pendingNav.hash = targetUrl.hash;
      return;
    }

    pendingNav?.controller.abort();
    const controller = new AbortController();
    const state = { pathSearch, hash: targetUrl.hash, controller };
    const fallbackHardNav = () => loc.assign(targetUrl.href);

    setPendingState(true);
    const navPromise = fetch(targetUrl.href, { signal: controller.signal })
      .then(
        async (res) => {
          if (drained || controller.signal.aborted) return;
          const finalUrl = new URL(res.url, loc.href);
          const contentType = res.headers.get("content-type") ?? "";
          if (
            !res.ok ||
            !contentType.includes("text/html") ||
            finalUrl.origin !== loc.origin
          ) {
            return fallbackHardNav();
          }

          const nextDoc = new DOMParser().parseFromString(
            await res.text(),
            "text/html",
          );
          if (drained || controller.signal.aborted) return;
          const nextMount = nextDoc.getElementById(mountId);
          if (!nextMount) return fallbackHardNav();

          const applySwap = () => {
            swapMatchingNodes(
              nextDoc,
              doc.head,
              doc.head,
              "style[data-nv-ssr],style[data-nv-ssr-chunk],style[data-nv-docs-appearance],style[data-nv-ssr-variant]",
            );
            swapMatchingNodes(
              nextDoc,
              doc,
              doc.body,
              'script[data-nv-state=snapshot],script[type="application/x-nv-query"]',
            );
            mountEl.replaceChildren(...nextMount.childNodes);
            if (nextDoc.documentElement.lang)
              doc.documentElement.lang = nextDoc.documentElement.lang;
            if (nextDoc.title) doc.title = nextDoc.title;
          };
          const reduced = !!win.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
          if (!reduced && typeof doc.startViewTransition === "function") {
            const dir = pushHistory ? "forward" : "back";
            doc.documentElement.dataset.nvVtDir = dir;
            const vt = doc.startViewTransition(applySwap);
            try {
              vt.types?.add?.(dir);
            } catch {}
            vt.finished?.finally?.(() => {
              delete doc.documentElement.dataset.nvVtDir;
            });
          } else {
            applySwap();
          }
          queue.length = 0;
          currentUrl = finalUrl.pathname + finalUrl.search;

          const finalHash = state.hash || finalUrl.hash;
          if (pushHistory) history.pushState(null, "", currentUrl + finalHash);
          win.dispatchEvent(
            new CustomEvent("nv:navigate", { detail: { url: currentUrl } }),
          );

          let fragmentId = finalHash.slice(1);
          try {
            fragmentId = decodeURIComponent(fragmentId);
          } catch {}
          const fragmentEl = fragmentId ? doc.getElementById(fragmentId) : null;
          if (fragmentEl) {
            fragmentEl.scrollIntoView();
          } else {
            win.scrollTo(0, 0);
          }
        },
        (err) => {
          const isAbort = err?.name === "AbortError";
          if (!drained && !controller.signal.aborted && !isAbort) {
            fallbackHardNav();
          }
        },
      )
      .finally(() => {
        if (pendingNav === state) {
          pendingNav = null;
          delete navRegistry[mountId];
          setPendingState(false);
        }
      });

    pendingNav = state;
    navRegistry[mountId] = navPromise;
  };

  const recordKeyDown = (ev, nodeId, insideMount) => {
    const { key, metaKey, ctrlKey } = ev;
    if (
      metaKey ||
      ctrlKey ||
      key === escapeKey ||
      (insideMount && key === "Enter")
    ) {
      ev.__n = 1;
      if ((metaKey || ctrlKey) && /^k$/i.test(key)) {
        ev.preventDefault();
      }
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
    const mouseEv = ev;
    const target = eventElement(ev);
    const anchor = target?.closest("a[href]");
    const href = anchor?.getAttribute("href")?.trim();
    const nodeId = resolveNodeId(target);

    if (!href || href === "#") {
      if (nodeId) {
        enqueue({
          k: "p",
          id: nodeId,
          x: mouseEv.clientX || 0,
          y: mouseEv.clientY || 0,
        });
      }
      return;
    }

    if (
      mouseEv.button ||
      mouseEv.metaKey ||
      mouseEv.ctrlKey ||
      mouseEv.shiftKey ||
      mouseEv.altKey ||
      anchor?.hasAttribute("download") ||
      anchor?.getAttribute("data-nv-hard-nav") === "true"
    ) {
      return;
    }

    const linkTarget = anchor?.getAttribute("target")?.trim();
    if (linkTarget && linkTarget.toLowerCase() !== "_self") return;

    let url;
    try {
      url = new URL(href, loc.href);
    } catch {
      return;
    }
    if (url.origin !== loc.origin || !/^https?:$/.test(url.protocol)) return;

    const pathSearch = url.pathname + url.search;
    if (!pendingNav && pathSearch === currentUrl) {
      if (url.hash && url.hash !== loc.hash) return;
      ev.preventDefault();
      return;
    }

    ev.preventDefault();
    navigate(url, true);
  };

  const onMountKeyDown = (ev) => {
    recordKeyDown(ev, resolveNodeId(eventElement(ev)) || 1, true);
  };

  const onWindowKeyDown = (ev) => {
    if (!ev.__n) {
      recordKeyDown(ev, 1, false);
    }
  };

  const onSubmit = (ev) => {
    ev.preventDefault();
    const target = eventElement(ev);
    const control = target?.querySelector("input,textarea,select") ?? target;

    enqueue({
      k: "s",
      id: resolveNodeId(target) || 1,
      v: control?.value || "",
    });
  };

  const onChange = (ev) => {
    const dataset = eventElement(ev)?.dataset;
    if (dataset) dataset.nvDirty = "1";
  };

  const onPopState = () => {
    if (!drained && (pendingNav || currentPathSearch() !== currentUrl)) {
      navigate(new URL(loc.href), false);
    }
  };

  const listeners = [
    ["click", onClick, mountEl],
    ["keydown", onMountKeyDown, mountEl],
    ["submit", onSubmit, mountEl],
    ["change", onChange, mountEl],
    ["keydown", onWindowKeyDown, win],
    ["popstate", onPopState, win],
  ];

  for (const [type, fn, target] of listeners) {
    target.addEventListener(type, fn);
  }

  (host.replay ??= {})[mountId] = () => {
    if (drained) return [];
    drained = true;
    for (const [type, fn, target] of listeners) {
      target.removeEventListener(type, fn);
    }
    pendingNav?.controller.abort();
    pendingNav = null;
    delete navRegistry[mountId];
    setPendingState(false);
    return queue.splice(0);
  };
};
