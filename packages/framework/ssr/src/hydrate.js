(() => {
  const script = document.currentScript;
  const controller = new AbortController();
  const start = () => {
    if (controller.signal.aborted) return;
    controller.abort();
    const module = document.createElement("script");
    module.type = "module";
    module.src = script.dataset.src;
    if (script.nonce) module.nonce = script.nonce;
    document.head.append(module);
  };
  if (script.dataset.nvBootStrategy === "paint") {
    requestAnimationFrame(() => requestAnimationFrame(start));
  } else {
    for (const event of ["pointerdown", "touchstart", "keydown", "focusin", "click"]) {
      document.addEventListener(event, start, {capture: true, passive: true, signal: controller.signal});
    }
  }
})();
