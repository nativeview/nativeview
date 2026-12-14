// Pre-hydration event capture and JS-SPA navigation fallback for a page root mount.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

interface NvHost {
  replay?: Record<string, () => PreHydrationEvent[]>;
  nav?: Record<string, Promise<void>>;
}

interface PreHydrationEvent {
  k: "p" | "k" | "s";
  id: number;
  t: number;
  x?: number;
  y?: number;
  key?: string;
  m?: boolean;
  c?: boolean;
  sh?: boolean;
  a?: boolean;
  v?: string;
}

interface PendingNav {
  pathSearch: string;
  hash: string;
  controller: AbortController;
}

export default (mountId: string, escapeKey: string): void => {
  const win = window;
  const doc = document;
  const loc = location;
  const host: NvHost = ((doc as unknown as { __nvHost?: NvHost }).__nvHost ??= {});
  const mountEl = doc.getElementById(mountId);
  if (!mountEl) return;

  const queue: PreHydrationEvent[] = [];
  let drained = false;
  let pendingNav: PendingNav | null = null;
  const navRegistry = (host.nav ??= {});

  const currentPathSearch = (): string => loc.pathname + loc.search;
  let currentUrl = currentPathSearch();

  const eventElement = (ev: Event): Element | null => {
    const raw = (ev.composedPath?.()[0] ?? ev.target) as Node | null;
    if (!raw) return null;
    return "closest" in raw ? (raw as Element) : raw.parentElement;
  };

  const resolveNodeId = (el: Element | null): number => {
    const node = el?.closest("[data-nv-id]") as HTMLElement | null;
    if (!node) return 0;
    const root = node.getRootNode() as ShadowRoot | Document;
    const owned = mountEl.contains(("host" in root && root.host) ? root.host : node);
    return owned ? +(node.dataset.nvId ?? 0) : 0;
  };

  const enqueue = (ev: Omit<PreHydrationEvent, "t">): void => {
    if (!drained && queue.length < 64) {
      queue.push({ ...ev, t: Date.now() });
    }
  };

  const swapMatchingNodes = (
    nextDoc: Document,
    removeFrom: ParentNode,
    appendTo: ParentNode,
    selector: string,
  ): void => {
    removeFrom.querySelectorAll(selector).forEach((el) => el.remove());
    appendTo.append(...nextDoc.querySelectorAll(selector));
  };

  const setPendingState = (active: boolean): void => {
    const rootDataset = doc.documentElement.dataset;
    if (active) {
      rootDataset.nvNav = "1";
      mountEl.setAttribute("aria-busy", "true");
    } else {
      delete rootDataset.nvNav;
      mountEl.removeAttribute("aria-busy");
    }
  };

  const navigate = (targetUrl: URL, pushHistory: boolean): void => {
    const pathSearch = targetUrl.pathname + targetUrl.search;
    if (pendingNav && pendingNav.pathSearch === pathSearch) {
      pendingNav.hash = targetUrl.hash;
      return;
    }

    pendingNav?.controller.abort();
    const controller = new AbortController();
    const state: PendingNav = { pathSearch, hash: targetUrl.hash, controller };
    const fallbackHardNav = (): void => loc.assign(targetUrl.href);

    setPendingState(true);
    const navPromise = fetch(targetUrl.href, { signal: controller.signal })
      .then(
        async (res) => {
          if (drained || controller.signal.aborted) return;
          const finalUrl = new URL(res.url, loc.href);
          const contentType = res.headers.get("content-type") ?? "";
          if (!res.ok || !contentType.includes("text/html") || finalUrl.origin !== loc.origin) {
            return fallbackHardNav();
          }

          const nextDoc = new DOMParser().parseFromString(await res.text(), "text/html");
          if (drained || controller.signal.aborted) return;
          const nextMount = nextDoc.getElementById(mountId);
          if (!nextMount) return fallbackHardNav();

          swapMatchingNodes(nextDoc, doc.head, doc.head, "style[data-nv-ssr],style[data-nv-ssr-chunk]");
          swapMatchingNodes(
            nextDoc,
            doc,
            doc.body,
            'script[data-nv-state=snapshot],script[type="application/x-nv-query"]',
          );
          mountEl.replaceChildren(...nextMount.childNodes);
          if (nextDoc.documentElement.lang) doc.documentElement.lang = nextDoc.documentElement.lang;
          if (nextDoc.title) doc.title = nextDoc.title;
          queue.length = 0;
          currentUrl = finalUrl.pathname + finalUrl.search;

          const finalHash = state.hash || finalUrl.hash;
          if (pushHistory) history.pushState(null, "", currentUrl + finalHash);
          win.dispatchEvent(new CustomEvent("nv:navigate", { detail: { url: currentUrl } }));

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
        (err: unknown) => {
          const isAbort = (err as { name?: string } | null)?.name === "AbortError";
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

  const recordKeyDown = (ev: KeyboardEvent, nodeId: number, insideMount: boolean): void => {
    const { key, metaKey, ctrlKey } = ev;
    if (metaKey || ctrlKey || key === escapeKey || (insideMount && key === "Enter")) {
      (ev as KeyboardEvent & { __n?: number }).__n = 1;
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

  const onClick = (ev: Event): void => {
    const mouseEv = ev as MouseEvent;
    const target = eventElement(ev);
    const anchor = target?.closest("a[href]") as HTMLAnchorElement | null;
    const href = anchor?.getAttribute("href")?.trim();
    const nodeId = resolveNodeId(target);

    if (!href || href === "#") {
      if (nodeId) {
        enqueue({ k: "p", id: nodeId, x: mouseEv.clientX || 0, y: mouseEv.clientY || 0 });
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

    let url: URL;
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

  const onMountKeyDown = (ev: Event): void => {
    recordKeyDown(ev as KeyboardEvent, resolveNodeId(eventElement(ev)) || 1, true);
  };

  const onWindowKeyDown = (ev: Event): void => {
    if (!(ev as KeyboardEvent & { __n?: number }).__n) {
      recordKeyDown(ev as KeyboardEvent, 1, false);
    }
  };

  const onSubmit = (ev: Event): void => {
    ev.preventDefault();
    const target = eventElement(ev);
    const control = (target?.querySelector("input,textarea,select") ?? target) as
      | HTMLInputElement
      | null;
    enqueue({ k: "s", id: resolveNodeId(target) || 1, v: control?.value || "" });
  };

  const onChange = (ev: Event): void => {
    const dataset = (eventElement(ev) as HTMLElement | null)?.dataset;
    if (dataset) dataset.nvDirty = "1";
  };

  const onPopState = (): void => {
    if (!drained && (pendingNav || currentPathSearch() !== currentUrl)) {
      navigate(new URL(loc.href), false);
    }
  };

  const listeners: Array<[string, EventListener, EventTarget]> = [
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

  (host.replay ??= {})[mountId] = (): PreHydrationEvent[] => {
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
