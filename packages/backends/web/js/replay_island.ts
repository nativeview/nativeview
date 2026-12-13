// Pre-hydration event capture for a lazily hydrated island mount.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

interface NvHost {
  replay?: Record<string, () => PreHydrationEvent[]>;
}

interface PreHydrationEvent {
  k: "p" | "s";
  id: number;
  t: number;
  x?: number;
  y?: number;
  v?: string;
}

export default (mountId: string): void => {
  const doc = document;
  const mountEl = doc.getElementById(mountId);
  if (!mountEl) return;

  const queue: PreHydrationEvent[] = [];
  let drained = false;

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

  const onClick = (ev: Event): void => {
    const mouseEv = ev as MouseEvent;
    const target = eventElement(ev);
    const href = target?.closest("a[href]")?.getAttribute("href")?.trim();
    const nodeId = resolveNodeId(target);
    if ((!href || href === "#") && nodeId) {
      enqueue({ k: "p", id: nodeId, x: mouseEv.clientX || 0, y: mouseEv.clientY || 0 });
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

  const listeners: Array<[string, EventListener]> = [
    ["click", onClick],
    ["submit", onSubmit],
    ["change", onChange],
  ];

  for (const [type, fn] of listeners) {
    mountEl.addEventListener(type, fn);
  }

  const host: NvHost = ((doc as unknown as { __nvHost?: NvHost }).__nvHost ??= {});
  (host.replay ??= {})[mountId] = (): PreHydrationEvent[] => {
    if (drained) return [];
    drained = true;
    for (const [type, fn] of listeners) {
      mountEl.removeEventListener(type, fn);
    }
    return queue.splice(0);
  };
};
