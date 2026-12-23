/**
 * Fast wheel scrolling of the kitchen-sink `DataGrid 10k×50` in real Chrome: the grid moves, no
 * displayed cell is ever empty, the live stylesheet does not grow with the distance scrolled, and
 * every cell shows its own row and column, in document order, once the scroll settles.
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

const settled = (s) => s.count > 0 && s.rows && s.cols && s.unique && s.nodeOrder && s.holes === 0;

const INSTALL = `(() => {
  const cell = document.querySelector('[data-testid$="-cell-3-1"]');
  let scroller = cell;
  while (scroller && scroller.scrollHeight <= scroller.clientHeight + 1000) scroller = scroller.parentElement;
  if (!scroller) return null;
  scroller.scrollIntoView({ block: 'center' });
  const canvas = scroller.firstElementChild;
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
      const view = scroller.getBoundingClientRect();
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
      let holes = 0;
      for (let x = 0.05; x < 1; x += 0.15) for (let y = 0.2; y < 1; y += 0.15)
        if (!document.elementFromPoint(view.left + view.width * x, view.top + view.height * y)?.closest('[data-testid*="-cell-"],[data-testid*="-hdr-"]')) holes++;
      return { count: cells.length, rows: lines('row', 'top'), cols: lines('col', 'left'), unique: names.size === cells.length, nodeOrder, holes };
    },
  };
  const r = scroller.getBoundingClientRect();
  return { x: r.left + r.width * 0.6, y: r.top + r.height * 0.6 };
})()`;

export async function runDataGridScrollSuite({ cdp, evalJs, waitForCondition, clickElement }) {
  await waitForCondition(cdp, "Virtualization demos", () => Boolean(document.querySelector('[data-testid="ks-vl-demo-datagrid"]')));
  await clickElement(cdp, findByTestId("ks-vl-demo-datagrid"), "Switch to DataGrid demo");
  await waitForCondition(cdp, "DataGrid cells", () => Boolean(document.querySelector('[data-testid$="-cell-3-1"]')));
  const at = await evalJs(cdp, INSTALL);
  if (!at) throw new Error("DataGrid scroll container not found");
  for (const { name, dx, dy, steps } of DIRECTIONS) {
    const before = await evalJs(cdp, "__grid.start(), [...__grid.offset(), __grid.rules()]");
    const sent = [];
    for (let i = 0; i < steps; i++) {
      sent.push(cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: dx, deltaY: dy }));
      await new Promise((r) => setTimeout(r, 16));
    }
    await Promise.all(sent);
    const fail = (msg, detail) => { throw new Error(`DataGrid ${name}: ${msg}: ${JSON.stringify(detail)}`); };
    let state;
    for (let i = 0; i < 40; i++) {
      await new Promise((r) => setTimeout(r, 50));
      state = await evalJs(cdp, "__grid.settled()");
      if (settled(state)) break;
    }
    const after = await evalJs(cdp, "(__grid.running = false, [...__grid.offset(), __grid.rules(), __grid.frames, __grid.empty])");
    if (Math.abs(after[0] - before[0]) < Math.abs(dx) * Math.min(3, steps) || Math.abs(after[1] - before[1]) < Math.abs(dy) * Math.min(10, steps)) {
      fail("the grid did not scroll", { before, after });
    }
    if (after[3] < steps / 4) fail("too few frames sampled to tell", after);
    if (after[4]) fail("displayed cells were empty", { frames: after[3], empty: after[4] });
    if (after[2] - before[2] > 40) fail("the stylesheet grows while scrolling", { before: before[2], after: after[2] });
    if (!settled(state)) fail("cells did not catch up", state);
    console.log(`    PASS DataGrid ${name}: ${Math.round(Math.hypot(after[0] - before[0], after[1] - before[1]))} px, ${after[3]} frames, 0 empty cells, ${after[2] - before[2]} new rules`);
  }
}
