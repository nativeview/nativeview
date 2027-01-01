import { runContainerQuerySuite } from "./container_query.mjs";
import { capturePng, findByTestId, getRect } from "./helpers.mjs";
import { runVirtualizationModesSuite } from "./virtualization.mjs";

/**
 * Section 5 & 5b: Layout & Virtualization (Tabs ARIA, SplitPane drag, ContainerQuery,
 * VirtualList controlled scroll + prepend anchoring + overscroll containment) and
 * Drag & Drop (lazy listeners, internal reorder, cross-effect, nested-child, external drop).
 */
export async function runLayoutAndDndSection({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  qaDir,
}) {
  await clickElement(cdp, findByTestId("ks-nav-layout"), "Navigate to Layout section");
  await waitForCondition(cdp, "Layout section mounted", () => Boolean(document.querySelector('[data-testid="section-layout"]')));
  await capturePng(cdp, qaDir, "desktop-05-layout");

  // Tabs ARIA parity
  const tabsAria = await evalJs(
    cdp,
    `(() => {
      const tab = document.querySelector('[data-testid="ks-tabs-tab-architecture"]');
      const controls = tab?.getAttribute('aria-controls');
      const panel = controls ? document.getElementById(controls) : null;
      const labelledBy = panel?.getAttribute('aria-labelledby');
      return {
        selected: tab?.getAttribute('aria-selected'),
        controlsOk: Boolean(panel),
        labelledByOk: Boolean(labelledBy && document.getElementById(labelledBy)),
      };
    })()`
  );
  if (tabsAria.selected !== "true" || !tabsAria.controlsOk || !tabsAria.labelledByOk) {
    throw new Error(`Tabs ARIA ID wiring failed: ${JSON.stringify(tabsAria)}`);
  }

  // SplitPane pointer-captured drag off-strip + no collapse on release!
  const spInfo = await evalJs(
    cdp,
    `(() => {
      const div = document.querySelector('[data-testid="ks-split-pane-divider"]');
      const pri = document.querySelector('[data-testid="ks-split-pane-primary"]');
      div.scrollIntoView({ block: 'center' });
      const dr = div.getBoundingClientRect();
      const pr = pri.getBoundingClientRect();
      return {
        cursor: getComputedStyle(div).cursor,
        dx: dr.left + dr.width / 2,
        dy: dr.top + dr.height / 2,
        w0: pr.width,
      };
    })()`
  );
  if (spInfo.cursor !== "col-resize") {
    throw new Error(`Expected SplitPane divider cursor=col-resize, got ${spInfo.cursor}`);
  }
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: spInfo.dx, y: spInfo.dy, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: spInfo.dx, y: spInfo.dy, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 5; i++) {
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: spInfo.dx + (i * 90) / 5,
      y: spInfo.dy + 120, // deliberately far outside the divider strip!
      button: "left",
      buttons: 1,
    });
    await new Promise((r) => setTimeout(r, 15));
  }
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: spInfo.dx + 90,
    y: spInfo.dy + 120,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await new Promise((r) => setTimeout(r, 80));
  const spAfter = await evalJs(
    cdp,
    `(() => {
      const pri = document.querySelector('[data-testid="ks-split-pane-primary"]');
      return { w1: pri.getBoundingClientRect().width, collapsed: pri.getAttribute('data-collapsed') };
    })()`
  );
  if (spAfter.collapsed !== "false" || spAfter.w1 < spInfo.w0 + 60) {
    throw new Error(`SplitPane off-strip drag failed or collapsed on release: before=${spInfo.w0} after=${JSON.stringify(spAfter)}`);
  }

  // A single click leaves the split alone, and a double click brings the first ratio back.
  const spWidth = () => evalJs(cdp, `document.querySelector('[data-testid="ks-split-pane-primary"]').getBoundingClientRect().width`);
  const spClick = async (clickCount) => {
    const at = await evalJs(
      cdp,
      `(() => { const r = document.querySelector('[data-testid="ks-split-pane-divider"]').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`
    );
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount });
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", buttons: 0, clickCount });
    await new Promise((r) => setTimeout(r, 80));
  };
  await new Promise((r) => setTimeout(r, 600));
  await spClick(1);
  const spSingle = await spWidth();
  await spClick(2);
  const spDouble = await spWidth();
  if (Math.abs(spSingle - spAfter.w1) > 1 || Math.abs(spDouble - spInfo.w0) > 1) {
    throw new Error(`SplitPane clicks: dragged=${spAfter.w1} single=${spSingle} double=${spDouble} first=${spInfo.w0}`);
  }

  await runContainerQuerySuite({ cdp, evalJs, waitForCondition, capturePng, qaDir });

  // VirtualList controlled scroll: Jump #500 -> wheel -> Jump #0 -> wheel -> repeat Jump #0!
  await clickElement(cdp, findByTestId("ks-vl-jump-500"), "VirtualList Jump #500");
  await waitForCondition(
    cdp,
    "VirtualList scrolled to Row #500 with scrollTop > 10000",
    () => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      const row = document.querySelector('[data-testid="ks-virtual-list-row-500"]');
      return vl && vl.scrollTop > 10000 && Boolean(row);
    }
  );
  const vlAfter500 = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      vl.scrollIntoView({ block: 'center' });
      const cs = getComputedStyle(vl);
      const r = vl.getBoundingClientRect();
      const row500 = document.querySelector('[data-testid="ks-virtual-list-row-500"]');
      return {
        scrollTop: vl.scrollTop,
        cx: r.left + r.width / 2,
        cy: r.top + r.height / 2,
        overscrollY: cs.overscrollBehaviorY,
        overflowAnchor: cs.overflowAnchor,
        row500RelTop: row500 ? row500.getBoundingClientRect().top - r.top : null,
      };
    })()`
  );
  if (vlAfter500.overscrollY !== "contain" || vlAfter500.overflowAnchor !== "none") {
    throw new Error(`Expected VirtualList CSS overscroll-behavior-y:contain & overflow-anchor:none, got ${JSON.stringify(vlAfter500)}`);
  }
  // Layer-2 prepend scroll anchoring: prepending 3 rows (+160px) keeps old row #500 (now #503)
  // visually pinned within <= 1.0px relative to the VirtualList viewport in live Chrome!
  await clickElement(cdp, findByTestId("ks-vl-prepend-3"), "VirtualList Prepend +3");
  await waitForCondition(
    cdp,
    "VirtualList shifted scrollTop by +160px and mounted row #503",
    `() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      const row503 = document.querySelector('[data-testid="ks-virtual-list-row-503"]');
      return vl && Boolean(row503) && vl.scrollTop >= ${vlAfter500.scrollTop + 150};
    }`
  );
  const vlAfterPrepend = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      vl.scrollIntoView({ block: 'center' });
      const r = vl.getBoundingClientRect();
      const row503 = document.querySelector('[data-testid="ks-virtual-list-row-503"]');
      return {
        scrollTop: vl.scrollTop,
        cx: r.left + r.width / 2,
        cy: r.top + r.height / 2,
        row503RelTop: row503 ? row503.getBoundingClientRect().top - r.top : null,
      };
    })()`
  );
  const anchorDrift = Math.abs(vlAfterPrepend.row503RelTop - vlAfter500.row500RelTop);
  if (!(anchorDrift <= 1.0)) {
    throw new Error(`VirtualList prepend anchor drifted ${anchorDrift}px: before=${JSON.stringify(vlAfter500)} after=${JSON.stringify(vlAfterPrepend)}`);
  }
  vlAfter500.scrollTop = vlAfterPrepend.scrollTop;
  vlAfter500.cx = vlAfterPrepend.cx;
  vlAfter500.cy = vlAfterPrepend.cy;
  await capturePng(cdp, qaDir, "desktop-05b-virtuallist-500");

  // Real CDP compositor mouse scroll gesture moves VirtualList freely (zero snap-back / lock-in).
  // Uses `Input.synthesizeScrollGesture` (`mouse`) rather than raw `mouseWheel` which is a known
  // macOS `--headless=new` Chromium compositor-ack hang after screenshot captures.
  const vlX = Math.round(vlAfter500.cx);
  const vlY = Math.round(vlAfter500.cy);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: vlX, y: vlY, button: "none" });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: vlX,
    y: vlY,
    yDistance: -260,
    speed: 1200,
    gestureSourceType: "mouse",
  });
  await waitForCondition(
    cdp,
    "VirtualList moved freely under real wheel scroll",
    `() => document.querySelector('[data-testid="ks-virtual-list"]').scrollTop > ${vlAfter500.scrollTop + 80}`
  );

  // Jump #0 -> wheel down -> repeat Jump #0!
  await clickElement(cdp, findByTestId("ks-vl-jump-0"), "VirtualList Jump #0 (1st)");
  await waitForCondition(
    cdp,
    "VirtualList returned to scrollTop === 0",
    () => document.querySelector('[data-testid="ks-virtual-list"]')?.scrollTop === 0
  );
  const vlZero = await getRect(evalJs, cdp, "ks-virtual-list");
  const zX = Math.round(vlZero.cx);
  const zY = Math.round(vlZero.cy);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: zX, y: zY, button: "none" });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: zX,
    y: zY,
    yDistance: -300,
    speed: 1200,
    gestureSourceType: "mouse",
  });
  await waitForCondition(
    cdp,
    "VirtualList scrolled away from 0 under mouseWheel",
    () => (document.querySelector('[data-testid="ks-virtual-list"]')?.scrollTop || 0) > 100
  );
  await clickElement(cdp, findByTestId("ks-vl-jump-0"), "VirtualList Jump #0 (2nd repeat)");
  await waitForCondition(
    cdp,
    "VirtualList repeated Jump #0 returned to scrollTop === 0",
    () => document.querySelector('[data-testid="ks-virtual-list"]')?.scrollTop === 0
  );

  // Live Chrome `overscroll-behavior-y: contain` check: wheel-up at VirtualList scrollTop === 0
  // must NOT chain into the outer scrollable ancestor.
  const containBefore = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      vl.scrollIntoView({ block: 'center' });
      let outer = vl.parentElement;
      while (outer && outer !== document.scrollingElement) {
        const cs = getComputedStyle(outer);
        if ((cs.overflowY === 'auto' || cs.overflowY === 'scroll') && outer.scrollHeight > outer.clientHeight + 20) {
          break;
        }
        outer = outer.parentElement;
      }
      if (!outer) outer = document.scrollingElement;
      if (outer.scrollTop < 120) outer.scrollTop = 120;
      const r = vl.getBoundingClientRect();
      return {
        outerScrollTop: outer.scrollTop,
        cx: r.left + r.width / 2,
        cy: r.top + r.height / 2,
      };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: Math.round(containBefore.cx),
    y: Math.round(containBefore.cy),
    button: "none",
  });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: Math.round(containBefore.cx),
    y: Math.round(containBefore.cy),
    yDistance: 240,
    speed: 1200,
    gestureSourceType: "mouse",
  });
  const containAfter = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      let outer = vl.parentElement;
      while (outer && outer !== document.scrollingElement) {
        const cs = getComputedStyle(outer);
        if ((cs.overflowY === 'auto' || cs.overflowY === 'scroll') && outer.scrollHeight > outer.clientHeight + 20) {
          break;
        }
        outer = outer.parentElement;
      }
      if (!outer) outer = document.scrollingElement;
      return { outerScrollTop: outer.scrollTop, innerScrollTop: vl.scrollTop };
    })()`
  );
  if (Math.abs(containAfter.outerScrollTop - containBefore.outerScrollTop) > 1.0) {
    throw new Error(
      `VirtualList overscroll-behavior-y:contain leaked wheel-up to outer scroller: before=${JSON.stringify(containBefore)} after=${JSON.stringify(containAfter)}`
    );
  }

  // 5a-vl. All 6 nativeview-virtual-list engine showcase modes (Auto-Measured, Carousel,
  // Masonry, Slivers + Sticky, Streaming Chat, Recycled 100k) + zero ResizeObserver loop warnings.
  await runVirtualizationModesSuite({ cdp, evalJs, waitForCondition, clickElement, qaDir });

  // 5a. Per-node LayoutEvent::Layout via lazy ResizeObserver (mount, dynamic growth, unmount cleanup)
  await runLayoutObserverCheck({ cdp, evalJs, waitForCondition, clickElement });

  // 5b. Drag & Drop: lazy listeners, internal reorder, nested-child dragleave, external OS multi-file drop
  const layoutDragAttached = await evalJs(
    cdp,
    `({
      any: window.__nvController?.has_any_drag_listeners(),
      src: window.__nvController?.has_drag_source_listeners(),
      dst: window.__nvController?.has_drop_target_listeners(),
    })`
  );
  if (!layoutDragAttached.any || !layoutDragAttached.src || !layoutDragAttached.dst) {
    throw new Error(`Expected lazy drag source & drop target listeners on Layout, got ${JSON.stringify(layoutDragAttached)}`);
  }

  // Internal drag Alpha -> slot-2 (Gamma): dragstart -> dragover (preventDefault + data-nv-drag-over) -> drop -> dragend
  const internalDragResult = await evalJs(
    cdp,
    `(() => {
      const src = document.querySelector('[data-testid="ks-drag-item-Alpha"]');
      const dst = document.querySelector('[data-testid="ks-drag-slot-2"]');
      if (!src || !dst) return { ok: false, reason: 'missing drag elements' };
      const dt = new DataTransfer();
      src.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 20, clientY: 20 }));
      const customMime = dt.getData('application/x-nv-ks-item');
      const overEv = new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 200, clientY: 20 });
      dst.dispatchEvent(overEv);
      const hasAttrDuringHover = dst.hasAttribute('data-nv-drag-over');
      const overPrevented = overEv.defaultPrevented;
      const dropEv = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 200, clientY: 20 });
      dst.dispatchEvent(dropEv);
      const hasAttrAfterDrop = dst.hasAttribute('data-nv-drag-over');
      src.dispatchEvent(new DragEvent('dragend', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 200, clientY: 20 }));
      return { ok: true, customMime, hasAttrDuringHover, overPrevented, dropPrevented: dropEv.defaultPrevented, hasAttrAfterDrop };
    })()`
  );
  if (
    !internalDragResult.ok ||
    internalDragResult.customMime !== "Alpha" ||
    !internalDragResult.overPrevented ||
    !internalDragResult.hasAttrDuringHover ||
    !internalDragResult.dropPrevented ||
    internalDragResult.hasAttrAfterDrop
  ) {
    throw new Error(`Internal drag check failed: ${JSON.stringify(internalDragResult)}`);
  }
  await waitForCondition(
    cdp,
    "Internal drag reordered Alpha after Gamma",
    () => (document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "").includes("order=[Beta, Gamma, Alpha]")
  );

  // Cross-effect internal drag (Move Draggable -> Copy DropZone) + dragover miss clearing data-nv-drag-over
  const crossEffectResult = await evalJs(
    cdp,
    `(() => {
      const src = document.querySelector('[data-testid="ks-drag-item-Beta"]');
      const slot0 = document.querySelector('[data-testid="ks-drag-slot-0"]');
      const zone = document.querySelector('[data-testid="ks-file-drop-zone"]');
      const outside = document.querySelector('[data-testid="ks-drag-reset"]');
      if (!src || !slot0 || !zone || !outside) return { ok: false };
      const dt = new DataTransfer();
      src.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 20, clientY: 20 }));
      // Transition directly via dragenter from Move slot-0 -> Copy file drop zone.
      slot0.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 40, clientY: 20 }));
      const enteredSlot0 = slot0.hasAttribute('data-nv-drag-over');
      zone.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      const slot0ClearedOnTransition = !slot0.hasAttribute('data-nv-drag-over');
      const attrOnZone = zone.hasAttribute('data-nv-drag-over');
      // Moving dragover onto a non-drop element must clear stale data-nv-drag-over.
      outside.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 10, clientY: 10 }));
      const clearedOnMiss = !zone.hasAttribute('data-nv-drag-over');
      // Re-enter and drop onto Copy zone.
      zone.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      const dropEv = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 });
      zone.dispatchEvent(dropEv);
      src.dispatchEvent(new DragEvent('dragend', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      return { ok: true, enteredSlot0, slot0ClearedOnTransition, attrOnZone, clearedOnMiss, dropPrevented: dropEv.defaultPrevented };
    })()`
  );
  if (
    !crossEffectResult.ok ||
    !crossEffectResult.enteredSlot0 ||
    !crossEffectResult.slot0ClearedOnTransition ||
    !crossEffectResult.attrOnZone ||
    !crossEffectResult.clearedOnMiss ||
    !crossEffectResult.dropPrevented
  ) {
    throw new Error(`Cross-effect / dragover-miss check failed: ${JSON.stringify(crossEffectResult)}`);
  }
  await waitForCondition(
    cdp,
    "Move Draggable dropped onto Copy DropZone",
    () => (document.querySelector('[data-testid="ks-drop-status"]')?.textContent || "").includes("Dropped: Beta")
  );
  // Reset counters before the nested-child external drop check (`leaves=0`).
  await clickElement(cdp, findByTestId("ks-drag-reset"), "Reset drag showcase after cross-effect test");
  await waitForCondition(
    cdp,
    "Drag showcase reset leaves=0",
    () => (document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "").includes("leaves=0")
  );

  // Nested-child hover check: entering child label & leaving zone with relatedTarget=child MUST NOT flicker or emit dragleave
  const nestedHoverResult = await evalJs(
    cdp,
    `(() => {
      const zone = document.querySelector('[data-testid="ks-file-drop-zone"]');
      const child = document.querySelector('[data-testid="ks-file-drop-child-label"]');
      const dt = new DataTransfer();
      dt.items.add(new File(['hello'], 'demo.txt', { type: 'text/plain' }));
      dt.items.add(new File(['{}'], 'meta.json', { type: 'application/json' }));
      zone.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      const enteredAttr = zone.hasAttribute('data-nv-drag-over');
      child.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 105, clientY: 105 }));
      zone.dispatchEvent(new DragEvent('dragleave', { bubbles: true, cancelable: true, dataTransfer: dt, relatedTarget: child, clientX: 105, clientY: 105 }));
      const retainedAttr = zone.hasAttribute('data-nv-drag-over');
      const overEv = new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 105, clientY: 105 });
      child.dispatchEvent(overEv);
      const dropEv = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 105, clientY: 105 });
      child.dispatchEvent(dropEv);
      const clearedAttr = !zone.hasAttribute('data-nv-drag-over');
      return { enteredAttr, retainedAttr, overPrevented: overEv.defaultPrevented, dropPrevented: dropEv.defaultPrevented, clearedAttr };
    })()`
  );
  if (
    !nestedHoverResult.enteredAttr ||
    !nestedHoverResult.retainedAttr ||
    !nestedHoverResult.overPrevented ||
    !nestedHoverResult.dropPrevented ||
    !nestedHoverResult.clearedAttr
  ) {
    throw new Error(`External multi-file / nested-child drop check failed: ${JSON.stringify(nestedHoverResult)}`);
  }
  await waitForCondition(
    cdp,
    "External multi-file drop rendered metadata with 0 spurious leaves",
    () => {
      const status = document.querySelector('[data-testid="ks-drop-status"]')?.textContent || "";
      const meta = document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "";
      return (
        status.includes("Files[2]:") &&
        status.includes("demo.txt (5B, text/plain)") &&
        status.includes("meta.json (2B, application/json)") &&
        meta.includes("kind=external") &&
        meta.includes("leaves=0")
      );
    }
  );
  // Read sandboxed File handle bytes back via WebAppController.read_dropped_file(handleId)
  const droppedRead = await evalJs(
    cdp,
    `(async () => {
      const meta = document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "";
      const m = meta.match(/handles=\\[([^\\]]+)\\]/);
      if (!m) return { ok: false, reason: 'missing handles in ' + meta };
      const handles = m[1].split(',').map((s) => s.trim()).filter(Boolean);
      if (handles.length !== 2) return { ok: false, reason: 'expected 2 handles, got ' + handles.length };
      const bytes0 = await window.__nvController.read_dropped_file(BigInt(handles[0]));
      const bytes1 = await window.__nvController.read_dropped_file(BigInt(handles[1]));
      const dec = new TextDecoder();
      return {
        ok: true,
        count: window.__nvController.dropped_file_count(),
        text0: dec.decode(bytes0),
        text1: dec.decode(bytes1),
      };
    })()`
  );
  if (!droppedRead.ok || droppedRead.text0 !== "hello" || droppedRead.text1 !== "{}" || droppedRead.count < 2) {
    throw new Error(`Sandboxed read_dropped_file check failed: ${JSON.stringify(droppedRead)}`);
  }
}

/**
 * Verifies per-node `LayoutEvent::Layout` delivery via `WebBackend`'s lazy shared `ResizeObserver`:
 * initial mount measurement (`use_node_rect` + `on_layout`), dynamic text/content growth, and
 * immediate observer disconnect & silence after unmount.
 */
export async function runLayoutObserverCheck({ cdp, evalJs, waitForCondition, clickElement }) {
  const parseReadout = `(() => {
    const el = document.querySelector('[data-testid="ks-lo-readout"]');
    const target = document.querySelector('[data-testid="ks-lo-target"]');
    const text = el?.textContent || '';
    const rectM = text.match(/rect=([0-9.]+)x([0-9.]+)/);
    const cbM = text.match(/on_layout=([0-9.]+)x([0-9.]+)/);
    const evM = text.match(/events=(\\d+)/);
    const domRect = target ? target.getBoundingClientRect() : null;
    return {
      text,
      hasObserver: window.__nvController?.has_layout_observer(),
      observerCount: window.__nvController?.layout_observer_count(),
      rectW: rectM ? Number(rectM[1]) : null,
      rectH: rectM ? Number(rectM[2]) : null,
      cbW: cbM ? Number(cbM[1]) : null,
      cbH: cbM ? Number(cbM[2]) : null,
      events: evM ? Number(evM[1]) : 0,
      domW: domRect ? domRect.width : null,
      domH: domRect ? domRect.height : null,
    };
  })()`;

  await waitForCondition(
    cdp,
    "LayoutObserver fired initial use_node_rect and on_layout on mount",
    () => {
      const text = document.querySelector('[data-testid="ks-lo-readout"]')?.textContent || "";
      return text.includes("rect=240.") && text.includes("on_layout=240.") && !text.includes("events=0");
    }
  );
  const initial = await evalJs(cdp, parseReadout);
  if (
    !initial.hasObserver ||
    initial.observerCount < 1 ||
    Math.abs(initial.rectW - initial.domW) > 1.5 ||
    Math.abs(initial.rectH - initial.domH) > 1.5 ||
    Math.abs(initial.cbW - initial.domW) > 1.5 ||
    Math.abs(initial.cbH - initial.domH) > 1.5
  ) {
    throw new Error(`LayoutObserver initial mount mismatch: ${JSON.stringify(initial)}`);
  }

  // Dynamic text/content growth expands height and fires updated rect + on_layout.
  await clickElement(cdp, findByTestId("ks-lo-toggle-grow"), "Grow LayoutObserver box content");
  await waitForCondition(
    cdp,
    "LayoutObserver fired updated height after dynamic content growth",
    `() => {
      const text = document.querySelector('[data-testid="ks-lo-readout"]')?.textContent || '';
      const m = text.match(/rect=[0-9.]+x([0-9.]+)/);
      return Boolean(m && Number(m[1]) > ${initial.rectH + 20});
    }`
  );
  const grown = await evalJs(cdp, parseReadout);
  if (
    grown.events <= initial.events ||
    Math.abs(grown.rectH - grown.domH) > 1.5 ||
    Math.abs(grown.cbH - grown.domH) > 1.5
  ) {
    throw new Error(`LayoutObserver dynamic growth mismatch: initial=${JSON.stringify(initial)} grown=${JSON.stringify(grown)}`);
  }

  // Unmounting the observed node clears use_node_rect, removes it from the lazy ResizeObserver
  // (decrementing observed count by 1; other VirtualList containers on the Layout section keep
  // their own observations active), and stops events for this target.
  await clickElement(cdp, findByTestId("ks-lo-toggle-mount"), "Unmount LayoutObserver target box");
  await waitForCondition(
    cdp,
    "LayoutObserver unmounted target and reset use_node_rect to none",
    () => {
      const text = document.querySelector('[data-testid="ks-lo-readout"]')?.textContent || "";
      return !document.querySelector('[data-testid="ks-lo-target"]') && text.includes("rect=none");
    }
  );
  await new Promise((r) => setTimeout(r, 60));
  const unmounted = await evalJs(cdp, parseReadout);
  if (grown.observerCount < 1) {
    throw new Error(`Expected >= 1 active ResizeObserver before unmount, got ${JSON.stringify(grown)}`);
  }
  const expectedAfterUnmount = grown.observerCount - 1;
  if (
    unmounted.observerCount !== expectedAfterUnmount ||
    unmounted.hasObserver !== (expectedAfterUnmount > 0)
  ) {
    throw new Error(
      `Expected lazy ResizeObserver count to drop by 1 (${grown.observerCount} -> ${expectedAfterUnmount}) on unmount, got ${JSON.stringify(unmounted)}`
    );
  }
  const eventsAfterUnmount = unmounted.events;
  await clickElement(cdp, findByTestId("ks-lo-toggle-grow"), "Toggle grow while unmounted");
  await new Promise((r) => setTimeout(r, 60));
  const stillQuiet = await evalJs(cdp, parseReadout);
  if (stillQuiet.events !== eventsAfterUnmount || stillQuiet.observerCount !== expectedAfterUnmount) {
    throw new Error(`LayoutObserver must stay silent after unmount: before=${eventsAfterUnmount} after=${JSON.stringify(stillQuiet)}`);
  }
}
