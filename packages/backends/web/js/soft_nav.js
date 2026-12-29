// Progressive soft navigation + persistent layout region coordinator (`data-nv-persist` /
// `X-NV-Persist`). Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default () => {
  const win = window;
  const doc = document;
  if (win.nvSoftNavInit) return;
  win.nvSoftNavInit = 1;

  const CACHE_MAX = 32;
  const CACHE_TTL = 30000;
  const KEY_RE = /^[A-Za-z0-9:_-]{1,64}$/;
  const cache = new Map();
  let navSeq = 0;
  let activeAc = null;
  let hoverTimer = 0;
  let hoverLink = null;
  let curUrl = location.href;
  let curPS = location.pathname + location.search;
  let histIdx =
    history.state && typeof history.state.nvIdx === "number" ? history.state.nvIdx : 0;

  // The browser finds the place in a page that is reloaded or come back to by a real load. Only between soft
  // changes it cannot: it would scroll the page that still stands there.
  const ownScroll = (own) => {
    try {
      if ("scrollRestoration" in history) history.scrollRestoration = own ? "manual" : "auto";
    } catch {}
  };
  win.addEventListener("pagehide", () => ownScroll(false));
  win.addEventListener("pageshow", () => {
    if (!needsLoad(doc, location.href)) ownScroll(true);
  });
  // Where each entry was left; its state keeps the place for a time after a reload. `shownIdx` is the entry
  // whose page stands there, which lags behind `histIdx` while the next one loads.
  const places = new Map();
  let shownIdx = histIdx;
  const savePlace = () => {
    const place = { x: win.scrollX, y: win.scrollY };
    places.set(shownIdx, place);
    return place;
  };

  // A page that is parsed and swapped in never runs its scripts and gets no declarative shadow roots, so a
  // page change is soft only where neither page needs them. The `LASTING` scripts act on the window or the
  // document: one run serves every page that carries the same one.
  const PERSIST_REGION = "[data-nv-persist]:not(script)";
  const LASTING =
    "[data-nv-soft-nav],[data-nv-reader-enhance],[data-nv-vt],[data-nv-theme],[data-nv-persist]";
  const RUNS =
    /^(?:module|importmap|(?:text|application)\/(?:x-)?(?:java|ecma)script|text\/(?:jscript|livescript))?$/i;
  const scriptRuns = (s) => {
    if (s.noModule) return false;
    const t = (s.getAttribute("type") || "").split(";")[0].trim();
    return RUNS.test(t);
  };
  const scriptKey = (s, base) => {
    const raw = s.getAttribute("src");
    if (raw != null) {
      try {
        return "src:" + new URL(raw, base).href;
      } catch {
        return "src:" + raw;
      }
    }
    return "txt:" + s.textContent;
  };
  const ran = new Set();
  let swapped = false;
  const syncRan = () => {
    for (const s of doc.scripts) {
      if (scriptRuns(s)) ran.add(scriptKey(s, location.href));
    }
  };
  syncRan();
  if (doc.readyState === "loading") {
    doc.addEventListener("DOMContentLoaded", syncRan, { once: true });
  }
  const needsLoad = (page, base = location.href) => {
    if (!swapped) syncRan();
    return (
      !!page.querySelector("template[shadowrootmode]") ||
      Array.from(page.scripts).some(
        (s) => scriptRuns(s) && !(s.matches(LASTING) && ran.has(scriptKey(s, base))),
      )
    );
  };
  // `assign` to the address the page already has, as after `popstate`, would at most move to its fragment.
  const load = (url) =>
    url.href === location.href ? location.reload() : location.assign(url.href);

  const persistHeader = () => {
    const out = [];
    const seen = new Set();
    for (const el of doc.querySelectorAll(PERSIST_REGION)) {
      const k = (el.getAttribute("data-nv-persist") || "").trim();
      if (k && KEY_RE.test(k) && !seen.has(k)) {
        seen.add(k);
        out.push(k);
        if (out.length >= 32) break;
      }
    }
    return out.join(",");
  };

  const skipPrefetch = () => {
    const c = navigator.connection;
    if (c && (c.saveData || c.effectiveType === "2g" || c.effectiveType === "slow-2g")) return true;
    const ds = doc.documentElement.dataset;
    return ds.nvDeviceTier === "constrained" || ds.nvTier === "constrained";
  };

  const resolveLink = (node) => {
    const a = node instanceof Element ? node.closest("a[href]") : null;
    if (!a || a.hasAttribute("data-nv-hard-nav") || a.hasAttribute("download")) return null;
    const rawHref = a.getAttribute("href") || "";
    if (!rawHref || rawHref.startsWith("#")) return null;
    const tgt = a.getAttribute("target");
    if (tgt && tgt !== "_self") return null;
    const rel = (a.getAttribute("rel") || "").toLowerCase().split(/\s+/);
    if (rel.includes("external") || rel.includes("nofollow")) return null;
    let url;
    try {
      url = new URL(a.href, location.href);
    } catch {
      return null;
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    if (url.origin !== location.origin) return null;
    if (url.pathname === location.pathname && url.search === location.search && url.hash) return null;
    return { a, url };
  };

  const loadHtml = (urlObj, forNav) => {
    const fetchUrl = urlObj.origin + urlObj.pathname + urlObj.search;
    const pHdr = persistHeader();
    const key = fetchUrl + "\0" + pHdr;
    const now = Date.now();
    const hit = cache.get(key);
    if (hit && !hit.ac.signal.aborted && now - hit.t <= CACHE_TTL) {
      cache.delete(key);
      cache.set(key, hit);
      if (forNav) activeAc = hit.ac;
      return hit.p;
    }
    if (hit) cache.delete(key);
    const ac = new AbortController();
    ac.signal.addEventListener(
      "abort",
      () => {
        if (cache.get(key)?.ac === ac) cache.delete(key);
      },
      { once: true },
    );
    if (forNav) activeAc = ac;
    const headers = { Accept: "text/html" };
    if (pHdr) headers["X-NV-Persist"] = pHdr;
    const p = fetch(fetchUrl, { headers, credentials: "same-origin", signal: ac.signal })
      .then(async (res) => {
        if (!res.ok) return null;
        const ct = (res.headers.get("content-type") || "").toLowerCase();
        if (!ct.includes("text/html")) return null;
        const finalUrl = res.url || fetchUrl;
        if (new URL(finalUrl, location.href).origin !== location.origin) return null;
        const cc = res.headers.get("cache-control") || "";
        const noStore = /(?:^|,)\s*no-store(?:\s*,|$)/i.test(cc);
        const html = await res.text();
        if (noStore && cache.get(key)?.p === p) cache.delete(key);
        return { html, finalUrl };
      })
      .catch((err) => {
        if (cache.get(key)?.p === p) cache.delete(key);
        if (err && err.name === "AbortError") return { aborted: true };
        return null;
      });
    if (cache.size >= CACHE_MAX) cache.delete(cache.keys().next().value);
    cache.set(key, { t: now, p, ac });
    return p;
  };

  const syncMeta = (nextDoc, sel, attr, valAttr) => {
    const nextEl = nextDoc.head.querySelector(sel);
    const curEl = doc.head.querySelector(sel);
    if (nextEl) {
      const val = nextEl.getAttribute(valAttr) || "";
      if (curEl) curEl.setAttribute(valAttr, val);
      else doc.head.appendChild(doc.importNode(nextEl, true));
    } else if (curEl && attr) {
      curEl.remove();
    }
  };

  const syncStyles = (nextDoc) => {
    const liveNonce = doc.head.querySelector("style[nonce]")?.nonce || "";
    const adoptStyle = (s) => {
      const node = doc.importNode(s, true);
      if (liveNonce) node.nonce = liveNonce;
      return node;
    };
    const isKeep = (el) => el.hasAttribute("data-nv-base") || el.hasAttribute("data-nv-reader");
    for (const s of nextDoc.head.querySelectorAll("style")) {
      if (isKeep(s)) {
        const attr = s.hasAttribute("data-nv-base") ? "data-nv-base" : "data-nv-reader";
        if (!doc.head.querySelector(`style[${attr}]`)) doc.head.appendChild(adoptStyle(s));
      }
    }
    for (const link of nextDoc.head.querySelectorAll('link[rel="stylesheet"][href]')) {
      const href = link.getAttribute("href");
      if (href && !doc.head.querySelector(`link[rel="stylesheet"][href="${CSS.escape(href)}"]`)) {
        doc.head.appendChild(doc.importNode(link, true));
      }
    }
    const oldDyn = [...doc.head.querySelectorAll("style")].filter((s) => !isKeep(s));
    const newDyn = [...nextDoc.head.querySelectorAll("style")].filter((s) => !isKeep(s));
    const same =
      oldDyn.length === newDyn.length &&
      oldDyn.every((s, i) => s.textContent === newDyn[i].textContent);
    if (!same) {
      for (const s of newDyn) doc.head.appendChild(adoptStyle(s));
      for (const s of oldDyn) s.remove();
    }
  };

  const syncActiveLinks = (regionEl, activeHref, activeClassAttr) => {
    let target;
    try {
      target = new URL(activeHref, location.origin);
    } catch {
      return;
    }
    const checkSearch = activeHref.includes("?");
    const classes = (activeClassAttr || "").trim().split(/\s+/).filter(Boolean);
    for (const a of regionEl.querySelectorAll("a[href]")) {
      let u;
      try {
        u = new URL(a.href, location.origin);
      } catch {
        continue;
      }
      const match =
        u.origin === location.origin &&
        u.pathname === target.pathname &&
        (!checkSearch || u.search === target.search);
      if (match) {
        a.setAttribute("aria-current", "page");
        for (const c of classes) a.classList.add(c);
      } else if (a.getAttribute("aria-current") === "page") {
        a.removeAttribute("aria-current");
        for (const c of classes) a.classList.remove(c);
      }
    }
  };

  const navigate = async (rawUrl, dir, push, savedScroll) => {
    const seq = ++navSeq;
    const prevUrl = curUrl;
    let urlObj;
    try {
      urlObj = new URL(rawUrl, location.href);
    } catch {
      location.assign(rawUrl);
      return;
    }
    if (activeAc) {
      try {
        activeAc.abort();
      } catch {}
      activeAc = null;
    }
    const result = await loadHtml(urlObj, true);
    if (seq !== navSeq) return;
    if (!result || result.aborted || typeof result.html !== "string") {
      if (!result?.aborted) load(urlObj);
      return;
    }
    const finalUrl = new URL(result.finalUrl || urlObj.href, location.href);
    if (urlObj.hash && !finalUrl.hash) finalUrl.hash = urlObj.hash;
    const nextDoc = new DOMParser().parseFromString(result.html, "text/html");
    if (!nextDoc?.body || needsLoad(nextDoc, finalUrl.href)) {
      load(urlObj);
      return;
    }

    const doSwap = () => {
      if (nextDoc.title) doc.title = nextDoc.title;
      syncMeta(nextDoc, 'meta[name="description"]', true, "content");
      syncMeta(nextDoc, 'link[rel="canonical"]', true, "href");
      syncStyles(nextDoc);

      const livePersist = new Map();
      const scrollSnaps = [];
      for (const el of doc.body.querySelectorAll(PERSIST_REGION)) {
        const k = (el.getAttribute("data-nv-persist") || "").trim();
        if (!k || livePersist.has(k)) continue;
        livePersist.set(k, el);
        const snap = [];
        for (const n of [el, ...el.querySelectorAll("*")]) {
          if (n.scrollTop || n.scrollLeft) snap.push([n, n.scrollLeft, n.scrollTop]);
        }
        scrollSnaps.push(snap);
      }

      const activeEl = doc.activeElement;
      let preservedFocus = null;
      let selStart = null;
      let selEnd = null;
      if (activeEl instanceof HTMLElement) {
        for (const el of livePersist.values()) {
          if (el.contains(activeEl)) {
            preservedFocus = activeEl;
            try {
              if ("selectionStart" in activeEl) {
                selStart = activeEl.selectionStart;
                selEnd = activeEl.selectionEnd;
              }
            } catch {}
            break;
          }
        }
      }

      const frag = doc.createDocumentFragment();
      while (nextDoc.body.firstChild) frag.appendChild(doc.adoptNode(nextDoc.body.firstChild));

      const persistedKeys = [];
      for (const incoming of frag.querySelectorAll(PERSIST_REGION)) {
        const k = (incoming.getAttribute("data-nv-persist") || "").trim();
        const liveEl = k ? livePersist.get(k) : null;
        if (!liveEl) continue;
        const activeHref = incoming.getAttribute("data-nv-active-href") || finalUrl.pathname;
        const activeCls =
          liveEl.getAttribute("data-nv-active-class") ||
          incoming.getAttribute("data-nv-active-class") ||
          "";
        syncActiveLinks(liveEl, activeHref, activeCls);
        incoming.replaceWith(liveEl);
        persistedKeys.push(k);
      }

      doc.body.replaceChildren(frag);
      swapped = true;
      for (const snap of scrollSnaps) {
        for (const [n, sl, st] of snap) {
          n.scrollLeft = sl;
          n.scrollTop = st;
        }
      }

      if (push) {
        histIdx += 1;
        history.pushState({ nvIdx: histIdx, nvScrollX: 0, nvScrollY: 0 }, "", finalUrl.href);
      }
      shownIdx = histIdx;
      curUrl = location.href;
      curPS = location.pathname + location.search;

      if (savedScroll) {
        win.scrollTo(savedScroll.x, savedScroll.y);
      } else if (finalUrl.hash) {
        const rawHash = finalUrl.hash.slice(1);
        let id = rawHash;
        try {
          id = decodeURIComponent(rawHash);
        } catch {}
        const anchor = doc.getElementById(id);
        if (anchor) anchor.scrollIntoView();
        else win.scrollTo(0, 0);
      } else {
        win.scrollTo(0, 0);
      }

      if (preservedFocus && preservedFocus.isConnected) {
        preservedFocus.focus({ preventScroll: true });
        if (typeof selStart === "number") {
          try {
            preservedFocus.setSelectionRange(selStart, selEnd ?? selStart);
          } catch {}
        }
      } else {
        const mainTarget = [...doc.querySelectorAll('main,[role="main"],h1')].find(
          (el) => !el.closest(PERSIST_REGION),
        );
        if (mainTarget instanceof HTMLElement) {
          if (!mainTarget.hasAttribute("tabindex")) mainTarget.setAttribute("tabindex", "-1");
          mainTarget.focus({ preventScroll: true });
        }
      }

      win.dispatchEvent(
        new CustomEvent("nv:navigate", {
          detail: { url: location.href, prevUrl, direction: dir, persistedKeys },
        }),
      );
    };

    const reduced = !!win.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
    if (
      typeof doc.startViewTransition === "function" &&
      !reduced &&
      doc.visibilityState !== "hidden"
    ) {
      doc.documentElement.dataset.nvVtDir = dir;
      try {
        const vt = doc.startViewTransition(doSwap);
        const noop = () => {};
        vt.ready?.catch?.(noop);
        vt.updateCallbackDone?.catch?.(noop);
        vt.finished?.catch?.(noop)?.finally?.(() => {
          delete doc.documentElement.dataset.nvVtDir;
        });
      } catch {
        delete doc.documentElement.dataset.nvVtDir;
        doSwap();
      }
    } else {
      doSwap();
    }
  };

  doc.addEventListener(
    "pointerenter",
    (ev) => {
      if (ev.pointerType === "touch" || skipPrefetch()) return;
      const hit = resolveLink(ev.target);
      if (!hit || hit.a === hoverLink || needsLoad(doc)) return;
      if (hoverTimer) clearTimeout(hoverTimer);
      hoverLink = hit.a;
      hoverTimer = setTimeout(() => {
        hoverTimer = 0;
        loadHtml(hit.url, false);
      }, 55);
    },
    true,
  );

  doc.addEventListener(
    "pointerleave",
    (ev) => {
      if (hoverLink && ev.target === hoverLink) {
        if (hoverTimer) clearTimeout(hoverTimer);
        hoverTimer = 0;
        hoverLink = null;
      }
    },
    true,
  );

  doc.addEventListener("focusin", (ev) => {
    if (skipPrefetch()) return;
    const hit = resolveLink(ev.target);
    if (hit && !needsLoad(doc)) loadHtml(hit.url, false);
  });

  doc.addEventListener("click", (ev) => {
    if (ev.defaultPrevented || ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey || ev.altKey)
      return;
    const hit = resolveLink(ev.target);
    if (!hit || needsLoad(doc)) return;
    ev.preventDefault();
    ownScroll(true);
    const { x, y } = savePlace();
    try {
      if (shownIdx === histIdx) {
        history.replaceState(
          { ...(history.state || {}), nvIdx: histIdx, nvScrollX: x, nvScrollY: y },
          "",
          location.href,
        );
      }
    } catch {}
    navigate(hit.url.href, "forward", true, null);
  });

  win.addEventListener("popstate", (ev) => {
    // A page with a program of its own answers for the entries it pushes.
    if (needsLoad(doc, location.href)) return;
    ownScroll(true);
    const nextPS = location.pathname + location.search;
    if (nextPS === curPS) {
      navSeq += 1;
      if (activeAc) {
        try {
          activeAc.abort();
        } catch {}
        activeAc = null;
      }
      histIdx = typeof ev.state?.nvIdx === "number" ? ev.state.nvIdx : shownIdx;
      curUrl = location.href;
      return;
    }
    const st = ev.state || {};
    const nextIdx = typeof st.nvIdx === "number" ? st.nvIdx : 0;
    if (shownIdx === histIdx) savePlace();
    const dir = nextIdx < histIdx ? "back" : "forward";
    histIdx = nextIdx;
    const savedScroll =
      places.get(nextIdx) ||
      (typeof st.nvScrollY === "number" ? { x: st.nvScrollX || 0, y: st.nvScrollY } : null);
    navigate(location.href, dir, false, savedScroll);
  });
};
