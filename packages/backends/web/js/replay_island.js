// Pre-hydration event capture for a lazily hydrated island mount.
// Compiled and minified at build time by `packages/backends/web/build.rs` (oxc).

export default (mountId) => {
  const doc = document;
  const mountEl = doc.getElementById(mountId);
  if (!mountEl) return;

  const queue = [];
  let drained = false;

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

  const onClick = (ev) => {
    const mouseEv = ev;
    const target = eventElement(ev);
    const href = target?.closest("a[href]")?.getAttribute("href")?.trim();
    const nodeId = resolveNodeId(target);
    if ((!href || href === "#") && nodeId) {
      enqueue({
        k: "p",
        id: nodeId,
        x: mouseEv.clientX || 0,
        y: mouseEv.clientY || 0,
      });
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

  const listeners = [
    ["click", onClick],
    ["submit", onSubmit],
    ["change", onChange],
  ];

  for (const [type, fn] of listeners) {
    mountEl.addEventListener(type, fn);
  }

  const host = (doc.__nvHost ??= {});
  (host.replay ??= {})[mountId] = () => {
    if (drained) return [];
    drained = true;
    for (const [type, fn] of listeners) {
      mountEl.removeEventListener(type, fn);
    }
    return queue.splice(0);
  };
};
