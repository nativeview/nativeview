/**
 * Fast wheel scrolling of the kitchen-sink `Grid 10k×50` in real Chrome: the grid moves, no
 * displayed cell is ever empty, the live stylesheet does not grow with the distance scrolled, and
 * every cell shows its own row and column, in document order and at its own height, once the scroll
 * settles.
 *
 * With `ScrollEdge::Hold` cells also cover the viewport before the app has seen a scroll. The jump
 * and the check run in one task, which is what the browser shows when it scrolls ahead. Frozen cells
 * are held by the same amount, so no row and no column is torn apart then.
 *
 * A wheel and a finger scroll the grid from its frozen cells too.
 */

import { findByTestId } from "./helpers.mjs";

const DIRECTIONS = [
  { name: "down", dx: 0, dy: 600, steps: 40 },
  { name: "up", dx: 0, dy: -600, steps: 40 },
  { name: "right", dx: 400, dy: 0, steps: 10 },
  { name: "left", dx: -400, dy: 0, steps: 10 },
  { name: "diagonal", dx: 100, dy: 600, steps: 20 },
  // Nothing follows a single notch, so its leftover work has to ask for its own frames.
  { name: "one notch", dx: 0, dy: 900, steps: 1 },
];

const settled = (s) => s.count > 0 && s.rows && s.cols && s.unique && s.nodeOrder && s.holes === 0 && s.misfits.length === 0;

const INSTALL = `(() => {
  const cell = document.querySelector('[data-testid$="-cell-3-1"]');
  const scroller = document.querySelector('[data-testid="ks-grid"]');
  if (!scroller) return null;
  scroller.scrollIntoView({ block: 'center' });
  const canvas = cell.parentElement;
  const CELL = /-cell-(\\d+)-(\\d+)$/;
  const shown = () => {
    const view = scroller.getBoundingClientRect();
    return [...canvas.children].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.right > view.left && r.left < view.right && r.bottom > view.top && r.top < view.bottom;
    });
  };
  const countRules = (list) => [...list].reduce((n, r) => n + 1 + (r.cssRules ? countRules(r.cssRules) : 0), 0);
  window.__grid = {
    scroller,
    frames: 0,
    empty: 0,
    running: false,
    // An overlay scrollbar may cover the last pixels, so those are measured, not hit.
    holes(top = 0.35) {
      const view = scroller.getBoundingClientRect();
      let holes = 0;
      for (let x = 0.2; x < 1; x += 0.15) for (let y = top; y < 0.93; y += 0.14)
        if (!document.elementFromPoint(view.left + view.width * x, view.top + view.height * y)?.closest('[data-testid*="-cell-"]')) holes++;
      const [end, right] = shown().reduce(([b, x], el) => { const r = el.getBoundingClientRect(); return [Math.max(b, r.bottom), Math.max(x, r.right)]; }, [0, 0]);
      return holes + (end < view.bottom - 1) + (right < view.right - 1);
    },
    jump(x, y) {
      scroller.scrollTo(x, y);
      return { holes: this.holes(), torn: this.torn(), moved: Math.abs(scroller.scrollLeft - x) < 2 && Math.abs(scroller.scrollTop - y) < 2 };
    },
    // Lines whose cells are not in one line on the screen, over all bands.
    torn() {
      const lines = new Map();
      for (const el of scroller.querySelectorAll('[data-testid*="-cell-"]')) {
        const at = CELL.exec(el.dataset.testid);
        const r = el.getBoundingClientRect();
        if (!at || !r.width) continue;
        for (const [line, place] of [['row ' + at[1], r.top], ['column ' + at[2], r.left]]) {
          const seen = lines.get(line) || [place, place];
          lines.set(line, [Math.min(seen[0], place), Math.max(seen[1], place)]);
        }
      }
      return [...lines].filter(([, [low, high]]) => high - low > 1).map(([line, places]) => line + ': ' + places);
    },
    // Whether every cell shows its own content. After a jump, a cell has its new place at once, and the name and the
    // content of the last one until a frame has time for it.
    atRest() {
      const s = this.settled();
      return s.rows && s.cols && s.holes === 0 && this.torn().length === 0;
    },
    offset: () => [scroller.scrollLeft, scroller.scrollTop],
    rules: () => [...document.adoptedStyleSheets, ...document.styleSheets].reduce((n, s) => n + countRules(s.cssRules), 0),
    start() {
      this.frames = 0;
      this.empty = 0;
      this.running = true;
      const sample = () => {
        this.frames++;
        for (const el of shown()) if (!el.textContent.trim()) this.empty++;
        if (this.running) requestAnimationFrame(sample);
      };
      requestAnimationFrame(sample);
    },
    // Wrapper and content are both named after the shown cell, so what is right follows from the
    // places: rows and columns must count up without gaps, repeats, or tears.
    settled() {
      const cells = shown().map((el) => {
        const [row, col] = (el.getAttribute('data-testid').match(/-cell-(\\d+)-(\\d+)$/) || []).slice(1).map(Number);
        const r = el.getBoundingClientRect();
        return { row, col, top: Math.round(r.top), left: Math.round(r.left) };
      });
      const lines = (key, at) => {
        const byPlace = new Map();
        for (const c of cells) (byPlace.get(c[at]) || byPlace.set(c[at], new Set()).get(c[at])).add(c[key]);
        const ids = [...byPlace].sort((a, b) => a[0] - b[0]).map(([, set]) => (set.size === 1 ? [...set][0] : NaN));
        return ids.every((id, i) => (i === 0 ? id >= 0 : id === ids[i - 1] + 1));
      };
      const names = new Set(cells.map((c) => c.row + ':' + c.col));
      // Tab and screen readers follow the node order.
      const nodeOrder = cells.every((c, i) => i === 0 || c.top > cells[i - 1].top || (c.top === cells[i - 1].top && c.left > cells[i - 1].left));
      // A row is as tall as its notes need, at least 34 px. A row of one line that is taller was
      // measured from the row the slot showed before. Others may keep the height they needed
      // before their column got wider.
      const misfits = shown().filter((el) => /-cell-(?!0-|1-)\\d+-1$/.test(el.dataset.testid)).map((el) => {
        const lines = [...el.querySelectorAll('*')].filter((e) => !e.childElementCount && e.textContent.trim()).map((e) => e.getBoundingClientRect());
        const text = Math.max(...lines.map((r) => r.bottom)) - Math.min(...lines.map((r) => r.top));
        return [Math.round(Math.max(34, text + 14)), Math.round(el.getBoundingClientRect().height), el.dataset.testid];
      }).filter(([own, height]) => height < own - 1 || (own === 34 && height !== 34));
      return { count: cells.length, misfits, rows: lines('row', 'top'), cols: lines('col', 'left'), unique: names.size === cells.length, nodeOrder, holes: this.holes(0.2) };
    },
  };
  const r = scroller.getBoundingClientRect();
  return { x: r.left + r.width * 0.6, y: r.top + r.height * 0.6 };
})()`;

export async function runGridScrollSuite({ cdp, evalJs, waitForCondition, clickElement }) {
  const roWarnings = [];
  const onConsole = (p) => {
    const text = (p.args || []).map((a) => (a.value !== undefined ? String(a.value) : a.description || "")).join(" ");
    if (/ResizeObserver/i.test(text)) roWarnings.push(`[console.${p.type}] ${text}`);
  };
  const onLog = (p) => {
    const text = String(p.entry?.text || "");
    if (/ResizeObserver/i.test(text)) roWarnings.push(`[log.${p.entry?.level || "unknown"}] ${text}`);
  };
  cdp.on("Runtime.consoleAPICalled", onConsole);
  cdp.on("Log.entryAdded", onLog);
  await evalJs(
    cdp,
    `(() => {
      window.__nvRoErrors = [];
      if (!window.__nvRoListenerInstalled) {
        window.__nvRoListenerInstalled = true;
        window.addEventListener('error', (e) => {
          if (/ResizeObserver/i.test(String(e.message || ''))) window.__nvRoErrors.push(String(e.message));
        });
      }
    })()`
  );
  try {
    await waitForCondition(cdp, "Virtualization demos", () => Boolean(document.querySelector('[data-testid="ks-vl-demo-grid"]')));
    await clickElement(cdp, findByTestId("ks-vl-demo-grid"), "Switch to Grid demo");
    await scrollEveryWay({ cdp, evalJs, waitForCondition }, "Free");
    await scrollFromFrozenCells({ cdp, evalJs, waitForCondition }, "Free");
    // A new grid starts where the last one was.
    await clickElement(cdp, findByTestId("ks-grid-top"), "Back to the top");
    await clickElement(cdp, findByTestId("ks-grid-edge"), "Hold the scroll edge");
    await scrollEveryWay({ cdp, evalJs, waitForCondition }, "Hold");
    await scrollFromFrozenCells({ cdp, evalJs, waitForCondition }, "Hold");
    for (const [x, y] of [[0, 3000], [0, 250000], [0, 249000], [3000, 249000], [0, 0]]) {
      const at = await jump({ cdp, evalJs, waitForCondition }, x, y);
      if (at.holes || at.torn.length || !at.moved) throw new Error(`Grid Hold: jump to ${x},${y} left the viewport uncovered or tore a line apart: ${JSON.stringify(at)}`);
      await atRest(cdp, waitForCondition);
    }
    // Let Blink's deferred `scrollend` fire so `Grid2D` exits `scrolling` mode and trims
    // speculative overscan observers cleanly before any following layout-observer check runs.
    await evalJs(
      cdp,
      `new Promise((resolve) => {
        let done = false;
        const finish = () => { if (!done) { done = true; requestAnimationFrame(() => requestAnimationFrame(resolve)); } };
        __grid.scroller.addEventListener('scrollend', finish, { once: true });
        setTimeout(finish, 350);
      })`
    );
    const pageRoErrors = await evalJs(cdp, `window.__nvRoErrors || []`);
    const allRo = [...roWarnings, ...pageRoErrors];
    if (allRo.length > 0) {
      throw new Error(`Grid emitted ${allRo.length} ResizeObserver loop warning(s): ${JSON.stringify(allRo.slice(0, 5))}`);
    }
    console.log("    PASS Grid Hold: cells cover the viewport before the app follows a jump (0 ResizeObserver loop warnings)");
  } finally {
    cdp.off?.("Runtime.consoleAPICalled", onConsole);
    cdp.off?.("Log.entryAdded", onLog);
  }
}

const atRest = (cdp, waitForCondition) => waitForCondition(cdp, "cells at rest", () => window.__grid.atRest());

/** Jumps in the task that finds the cells at rest: the grid goes on to prepare cells around the viewport. */
async function jump({ cdp, evalJs, waitForCondition }, x, y) {
  await waitForCondition(cdp, "cells at rest before a jump", `() => window.__grid.atRest() && Boolean(window.__jumped = window.__grid.jump(${x}, ${y}))`);
  return evalJs(cdp, "window.__jumped");
}

/** Scrolls with a wheel and with a finger that begin on a frozen cell. */
async function scrollFromFrozenCells({ cdp, evalJs, waitForCondition }, edge) {
  const places = await evalJs(
    cdp,
    `(() => {
      const view = __grid.scroller.getBoundingClientRect();
      const corner = document.querySelector('[data-testid="ks-grid-frozen-corner"]').getBoundingClientRect();
      const [x, y] = [corner.left + corner.width / 2, corner.top + corner.height / 4];
      return { corner: [x, y], title: [view.left + view.width * 0.7, y], name: [x, view.top + view.height * 0.7] };
    })()`
  );
  const rest = () => atRest(cdp, waitForCondition);
  for (const [place, [x, y]] of Object.entries(places)) {
    for (const source of ["mouse", "touch"]) {
      await jump({ cdp, evalJs, waitForCondition }, 1000, 9000);
      await rest();
      const from = await evalJs(cdp, "__grid.offset()");
      await cdp.send("Input.synthesizeScrollGesture", { x, y, yDistance: -120, gestureSourceType: source, preventFling: true });
      await rest();
      const down = await evalJs(cdp, "__grid.offset()");
      await cdp.send("Input.synthesizeScrollGesture", { x, y, xDistance: -60, gestureSourceType: source, preventFling: true });
      await rest();
      const right = await evalJs(cdp, "__grid.offset()");
      if (down[1] - from[1] < 60 || right[0] - down[0] < 30) {
        throw new Error(`Grid ${edge}: a ${source} on the ${place} does not scroll: ${JSON.stringify({ from, down, right })}`);
      }
    }
  }
  console.log(`    PASS Grid ${edge}: a wheel and a finger scroll both ways from the corner, a title and a name`);
}

async function scrollEveryWay({ cdp, evalJs, waitForCondition }, edge) {
  await waitForCondition(cdp, "Grid cells", () => Boolean(document.querySelector('[data-testid$="-cell-3-1"]')));
  const at = await evalJs(cdp, INSTALL);
  if (!at) throw new Error("Grid scroll container not found");
  for (const { name, dx, dy, steps } of DIRECTIONS) {
    const before = await evalJs(cdp, "__grid.start(), [...__grid.offset(), __grid.rules()]");
    const sent = [];
    for (let i = 0; i < steps; i++) {
      sent.push(cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: dx, deltaY: dy }));
      await new Promise((r) => setTimeout(r, 16));
    }
    await Promise.all(sent);
    const fail = (msg, detail) => { throw new Error(`Grid ${edge} ${name}: ${msg}: ${JSON.stringify(detail)}`); };
    // The cells can be in place between two wheel events, so the position has to rest too.
    let state;
    let last;
    for (let i = 0; i < 100; i++) {
      await new Promise((r) => setTimeout(r, 50));
      const offset = await evalJs(cdp, "__grid.offset().join()");
      state = await evalJs(cdp, "__grid.settled()");
      if (settled(state) && offset === last) break;
      last = offset;
    }
    const after = await evalJs(cdp, "(__grid.running = false, [...__grid.offset(), __grid.rules(), __grid.frames, __grid.empty])");
    if (Math.abs(after[0] - before[0]) < Math.abs(dx) * Math.min(3, steps) || Math.abs(after[1] - before[1]) < Math.abs(dy) * Math.min(10, steps)) {
      fail("the grid did not scroll", { before, after });
    }
    if (after[3] < steps / 4) fail("too few frames sampled to tell", after);
    if (after[4]) fail("displayed cells were empty", { frames: after[3], empty: after[4] });
    if (after[2] - before[2] > 40) fail("the stylesheet grows while scrolling", { before: before[2], after: after[2] });
    if (!settled(state)) fail("cells did not catch up", state);
    console.log(`    PASS Grid ${edge} ${name}: ${Math.round(Math.hypot(after[0] - before[0], after[1] - before[1]))} px, ${after[3]} frames, 0 empty cells, ${after[2] - before[2]} new rules`);
  }
}
