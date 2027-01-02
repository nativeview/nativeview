/**
 * The kitchen-sink deals in a `CollectionView`, in real Chrome: selecting, editing, undoing, copying and pasting with
 * the pointer and the keyboard, sorting from a header, a menu that has the keys, a calendar near the edge of the window,
 * the rows that screen readers get, a list on a phone with a swipe, and 10,000 x 50 cells that show the right record while the wheel turns.
 */

import { runBoardSuite } from "./board.mjs";
import { runGallerySuite } from "./gallery.mjs";
import { ALT, MOD, SHIFT, expect, key, textOf } from "./collection_helpers.mjs";
import { capturePng, findByTestId, setViewport } from "./helpers.mjs";
import { runStyleCostCheck } from "./style_cost.mjs";

export async function runCollectionSuite(ctx) {
  const { cdp, evalJs, waitForCondition, clickElement } = ctx;
  // The clipboard of a headless browser belongs to nobody, so this page has its own.
  await evalJs(cdp, `(() => {
    let held = '';
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
      writeText: async (text) => { held = text; window.__copied = text; },
      readText: async () => held,
    } });
  })()`);
  await waitForCondition(cdp, "The demos of the lists", () => Boolean(document.querySelector('[data-testid="ks-vl-demo-deals"]')));
  await clickElement(cdp, findByTestId("ks-vl-demo-deals"), "Switch to the deals");
  await editInTable(ctx);
  await sortFromHeader(ctx);
  await menuWithKeys(ctx);
  await calendarAtTheEdge(ctx);
  await rowsForScreenReaders(ctx);
  await listOnPhone(ctx);
  await setViewport(cdp, 1280, 840, false);
  await runBoardSuite(ctx);
  await setViewport(cdp, 1280, 840, false);
  await runGallerySuite(ctx);
  const page = await evalJs(cdp, `(({ scrollTop, scrollHeight, clientHeight }) => ({ scrollTop, below: scrollHeight - clientHeight }))(document.scrollingElement)`);
  expect(page.scrollTop === 0 && page.below === 0, "the page itself has nothing to scroll", page);
  await setViewport(cdp, 1280, 840, false);
  await clickElement(cdp, findByTestId("ks-vl-demo-sheet"), "Switch to the sheet");
  await scrollSheet({ cdp, evalJs, waitForCondition, clickElement });
  await runStyleCostCheck(ctx);
}

async function editInTable({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  await waitForCondition(cdp, "The deals as a table", () => Boolean(document.querySelector('[data-testid="ks-deals-cell-1-0"]')));
  await capturePng(cdp, qaDir, "collection-1-table");
  const edges = await evalJs(cdp, `[...document.querySelectorAll('[data-testid^="ks-deals-edge-"]')].map((el) => getComputedStyle(el).borderInlineEndColor)`);
  expect(edges.length >= 6 && edges.every((color) => color === "rgba(0, 0, 0, 0)"), "nothing stands between the headings until the pointer is there", edges);
  const before = await textOf(evalJs, cdp, "ks-deals-cell-1-0");
  await clickElement(cdp, findByTestId("ks-deals-cell-1-0"), "Select a cell");
  await key(cdp, "Enter");
  await waitForCondition(cdp, "An editor with the focus", () => document.activeElement?.tagName === "INPUT");
  const editor = await evalJs(cdp, `(() => { const e = document.activeElement; return { value: e.value, from: e.selectionStart, to: e.selectionEnd }; })()`);
  expect(editor.value === before && editor.from === 0 && editor.to === before.length, "the editor has the text, all of it selected", { editor, before });
  await cdp.send("Input.insertText", { text: "Harbour bridge" });
  await key(cdp, "Enter");
  await waitForCondition(cdp, "The new name in the cell", () => document.querySelector('[data-testid="ks-deals-cell-1-0"]')?.textContent === "Harbour bridge");
  await waitForCondition(cdp, "No editor, and the focus still in the table", () =>
    document.activeElement?.tagName !== "INPUT" && Boolean(document.activeElement?.closest('[data-testid="ks-deals-root"]')));
  await key(cdp, "z", MOD);
  await waitForCondition(cdp, "The old name again", `() => document.querySelector('[data-testid="ks-deals-cell-1-0"]')?.textContent === ${JSON.stringify(before)}`);

  // Escape leaves everything as it was.
  await clickElement(cdp, findByTestId("ks-deals-cell-1-0"), "Select it again");
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Q", code: "KeyQ", text: "Q", unmodifiedText: "Q", windowsVirtualKeyCode: 81 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Q", code: "KeyQ", windowsVirtualKeyCode: 81 });
  await waitForCondition(cdp, "Typing starts an edit with that letter, once", () => document.activeElement?.value === "Q");
  await key(cdp, "Escape");
  await waitForCondition(cdp, "Escape ends it", () => document.activeElement?.tagName !== "INPUT");
  expect((await textOf(evalJs, cdp, "ks-deals-cell-1-0")) === before, "Escape changes nothing", before);

  // Two cells down and one to the right are copied, and pasted over three others.
  await key(cdp, "ArrowDown", SHIFT);
  await key(cdp, "c", MOD);
  await waitForCondition(cdp, "Two copied names", () => window.__copied?.split("\n").length === 2);
  const copied = await evalJs(cdp, "window.__copied");
  const shown = [before, await textOf(evalJs, cdp, "ks-deals-cell-2-0")];
  expect(copied === shown.join("\n"), "the clipboard has the names", { copied, shown });
  await clickElement(cdp, findByTestId("ks-deals-cell-3-0"), "Select another cell");
  // Chrome only pastes for keys of a person, so the paste that follows them is sent from here.
  await evalJs(cdp, `window.addEventListener('keydown', (e) => { if (e.key === 'v') window.__pasteKeyTaken = e.defaultPrevented; }, { once: true })`);
  await key(cdp, "v", MOD);
  const paste = await evalJs(cdp, `(() => {
    const data = new DataTransfer();
    data.setData('text/plain', window.__copied);
    const goesOn = document.activeElement.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    return { keyTaken: window.__pasteKeyTaken, goesOn };
  })()`);
  expect(paste.keyTaken === false && paste.goesOn === false, "the key is left to the browser, and the table takes the paste", paste);
  await waitForCondition(cdp, "The names in the other cells", `() => document.querySelector('[data-testid="ks-deals-cell-4-0"]')?.textContent === ${JSON.stringify(shown[1])}`);
  await key(cdp, "z", MOD);
  await waitForCondition(cdp, "One undo takes the paste back", `() => document.querySelector('[data-testid="ks-deals-cell-4-0"]')?.textContent !== ${JSON.stringify(shown[1])}`);
  console.log("    PASS Collection table: edit, undo, Escape, copy and paste with the keyboard");
}

async function sortFromHeader({ cdp, evalJs, waitForCondition, clickElement }) {
  await clickElement(cdp, findByTestId("ks-deals-grouped"), "No groups");
  await clickElement(cdp, findByTestId("ks-deals-head-0"), "Sort by name");
  await waitForCondition(cdp, "Names from A to Z", () => {
    const names = [...document.querySelectorAll('[data-testid^="ks-deals-cell-"][data-testid$="-0"]')]
      .map((el) => [Number(el.dataset.testid.split("-").at(-2)), el.textContent]).sort((a, b) => a[0] - b[0]).map(([, name]) => name);
    return names.length > 5 && names.every((name, i) => i === 0 || names[i - 1].localeCompare(name, "en") <= 0);
  });
  const order = () => evalJs(cdp, `document.querySelector('[data-testid="ks-deals-head-0"]').closest('[aria-sort]')?.getAttribute('aria-sort') ?? "none"`);
  expect((await order()) === "ascending", "screen readers hear the order", await order());
  // From Z to A, and then in the order that people have set by hand.
  await clickElement(cdp, findByTestId("ks-deals-head-0"), "Sort the other way round");
  expect((await order()) === "descending", "the other way round", await order());
  await clickElement(cdp, findByTestId("ks-deals-head-0"), "Do not sort");
  expect((await order()) === "none", "a third click takes the order away", await order());
  await clickElement(cdp, findByTestId("ks-deals-grouped"), "Groups again");
  console.log("    PASS Collection table: a click on a header sorts");
}

/** The menu of a column takes the focus, and gives it back. */
async function menuWithKeys({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  const inTable = () => document.activeElement?.dataset.testid === "ks-deals-grid";
  await clickElement(cdp, findByTestId("ks-deals-cell-1-3"), "Select an amount");
  await key(cdp, "ArrowDown", ALT);
  await waitForCondition(cdp, "The menu with the focus", () => document.activeElement?.dataset.testid === "ks-deals-menu");
  const active = () => evalJs(cdp, `document.getElementById(document.activeElement.getAttribute('aria-activedescendant'))?.dataset.testid ?? null`);
  expect((await active()) === "ks-deals-menu-item-sort-up", "its first item is active", await active());
  const top = () => evalJs(cdp, `document.querySelector('[data-testid="ks-deals-cell-1-3"]').getBoundingClientRect().top`);
  const before = await top();
  await key(cdp, "ArrowDown");
  await waitForCondition(cdp, "The next item", () =>
    document.getElementById(document.activeElement.getAttribute("aria-activedescendant"))?.dataset.testid === "ks-deals-menu-item-sort-down");
  // A page scrolls smoothly, so it takes a moment until that would show.
  await new Promise((r) => setTimeout(r, 300));
  expect((await top()) === before, "the keys of the menu do not scroll the page", { before, after: await top() });
  await capturePng(cdp, qaDir, "collection-4-menu");
  await key(cdp, "Escape");
  await waitForCondition(cdp, "The focus is back in the table", inTable);
  await waitForCondition(cdp, "The menu has faded out", () => !document.querySelector('[data-testid="ks-deals-menu-item-sort-up"]'));
  const cursor = await evalJs(cdp, `document.activeElement.getAttribute('aria-activedescendant')`);
  expect(cursor === "ks-deals-cell-1-3", "the cursor stays where it was", cursor);
  console.log("    PASS Collection table: the menu of a column has the keys while it is open");
}

/** A calendar near the bottom of the window opens upwards. In a window that is too low for it, all of it stays on the screen. */
async function calendarAtTheEdge({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  const size = await evalJs(cdp, "({ width: innerWidth, height: innerHeight })");
  const days = '[data-testid^="ks-deals-cell-3-4-editor-calendar-cell-"]';
  for (const [name, height] of [["low", size.height], ["in the middle of a low window", 420]]) {
    await setViewport(cdp, size.width, height, false);
    await clickElement(cdp, findByTestId("ks-deals-cell-3-4"), "Select a date");
    // The window ends right below the cell, or the cell is in the middle of a window that is lower than two calendars.
    const cell = await evalJs(cdp, `(() => {
      const cell = document.querySelector('[data-testid="ks-deals-cell-3-4"]');
      cell.scrollIntoView({ block: ${height === size.height ? "'end'" : "'center'"} });
      const r = cell.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, room: innerHeight - r.bottom };
    })()`);
    await key(cdp, "Enter");
    await waitForCondition(cdp, `The calendar ${name}`, () => Boolean(document.querySelector('[data-testid="ks-deals-cell-3-4-editor-calendar-dialog"]')));
    await new Promise((r) => setTimeout(r, 400));
    const calendar = await evalJs(cdp, `(() => {
      const panel = document.querySelector('[data-testid="ks-deals-cell-3-4-editor-calendar-dialog"]');
      const r = panel.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, height: r.height, content: panel.scrollHeight, window: innerHeight };
    })()`);
    await capturePng(cdp, qaDir, `collection-5-calendar-${height}`);
    expect(calendar.top >= 0 && calendar.bottom <= calendar.window + 0.5, `all of the calendar ${name} is on the screen`, { cell, calendar });
    expect(calendar.height >= calendar.content - 1 && calendar.height > 250, `the calendar ${name} is not squashed`, { cell, calendar });
    if (height === size.height) expect(calendar.bottom <= cell.top + 1, "it opens upwards", { cell, calendar });
    // Going through the months is part of the edit. A press on a day is the end of it, because the field has no time.
    const month = await evalJs(cdp, `document.querySelector('${days}').dataset.testid`);
    await clickElement(cdp, findByTestId("ks-deals-cell-3-4-editor-calendar-next-month"), "The next month");
    await waitForCondition(cdp, "The next month is there, and the field still has the focus", `() =>
      document.querySelector('${days}').dataset.testid !== ${JSON.stringify(month)} &&
      document.activeElement?.dataset.testid === "ks-deals-cell-3-4-editor-input"`);
    const picked = await evalJs(cdp, `document.querySelectorAll('${days}')[10].dataset.testid.slice(-10)`);
    await clickElement(cdp, `document.querySelectorAll('${days}')[10]`, "Another day");
    await waitForCondition(cdp, "The calendar is closed", () => !document.querySelector('[data-testid="ks-deals-cell-3-4-editor-calendar-dialog"]'));
    await waitForCondition(cdp, "The table has the focus", () => document.activeElement?.dataset.testid === "ks-deals-grid");
    const [text, year] = [await textOf(evalJs, cdp, "ks-deals-cell-3-4"), picked.slice(0, 4)];
    expect(text.includes(year) && text.includes(String(Number(picked.slice(-2)))), "the day is in the cell", { picked, text });
  }
  await setViewport(cdp, size.width, size.height, false);
  console.log("    PASS Collection table: a calendar opens where there is room for it");
}

/** What Chrome tells screen readers: a table has rows, and these have cells. */
async function rowsForScreenReaders({ cdp, waitForCondition }) {
  await waitForCondition(cdp, "A table with groups", () => document.querySelector('[data-testid="ks-deals-grid"]')?.getAttribute("role") === "treegrid");
  await cdp.send("Accessibility.enable");
  try {
    const { nodes } = await cdp.send("Accessibility.getFullAXTree");
    const byId = new Map(nodes.map((node) => [node.nodeId, node]));
    const role = (node) => node.role?.value;
    const property = (node, name) => node.properties?.find((p) => p.name === name)?.value?.value;
    // Nodes without a meaning of their own can lie between a row and its cells.
    const below = (node) => (node.childIds ?? []).map((id) => byId.get(id)).filter(Boolean)
      .flatMap((child) => (child.ignored || ["generic", "none"].includes(role(child)) ? below(child) : [child]));
    const grid = nodes.find((node) => role(node) === "treegrid");
    expect(grid?.name?.value === "Deals", "there is a table with a name", grid);
    const rows = below(grid).filter((node) => role(node) === "row");
    const cells = rows.map((row) => below(row).map(role));
    expect(rows.length >= 8, "it has rows", rows.length);
    expect(cells[0].length >= 5 && cells[0].every((cell) => cell === "columnheader"), "the first has the headers", cells[0]);
    expect(cells.slice(1).every((row) => row[0] === "rowheader" && row.length >= 5), "every other begins with a name", cells);
    const levels = rows.map((row) => property(row, "level"));
    expect(levels[1] === 1 && levels[2] === 2, "a row says on which level it is", levels);
    const loose = nodes.filter((node) => ["gridcell", "rowheader", "columnheader"].includes(role(node)) && !node.ignored).length;
    expect(loose === cells.flat().length, "no cell is outside of a row", { loose, inRows: cells.flat().length });
  } finally {
    await cdp.send("Accessibility.disable");
  }
  console.log("    PASS Collection table: screen readers get rows with cells");
}

async function listOnPhone({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  await setViewport(cdp, 390, 844, true);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true });
  try {
    await waitForCondition(cdp, "The deals as a list", () => Boolean(document.querySelector('[data-testid^="ks-deals-line-"]')) && !document.querySelector('[data-testid^="ks-deals-cell-"]'));
    // It opens where the cursor was in the table, which may be far down.
    await waitForCondition(cdp, "The first deal", () => {
      for (const el of document.querySelectorAll('[data-testid="ks-deals-root"] *')) if (el.scrollTop > 0) el.scrollTop = 0;
      return Boolean(document.querySelector('[data-testid="ks-deals-line-1"]'));
    });
    const at = await evalJs(cdp, `(() => {
      const line = document.querySelector('[data-testid="ks-deals-line-1"]');
      line.scrollIntoView({ block: 'center' });
      const r = line.getBoundingClientRect();
      return { left: r.left, right: r.right, y: r.top + r.height / 2, height: r.height, overflow: document.scrollingElement.scrollWidth - innerWidth };
    })()`);
    expect(at.height >= 44, "a line is high enough for a finger", at);
    await capturePng(cdp, qaDir, "collection-2-list");
    const touch = (type, x) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: x === undefined ? [] : [{ x, y: at.y, id: 1 }] });
    await touch("touchStart", at.right - 40);
    for (let moved = 10; moved <= 110; moved += 10) {
      await touch("touchMove", at.right - 40 - moved);
      await new Promise((r) => setTimeout(r, 16));
    }
    await touch("touchEnd");
    await waitForCondition(cdp, "Delete is uncovered", () => {
      const button = document.querySelector('[data-testid="ks-deals-delete-1"]')?.getBoundingClientRect();
      const front = document.querySelector('[data-testid="ks-deals-line-1-front"]')?.getBoundingClientRect();
      return button && front && button.width >= 80 && Math.abs(front.right - button.left) < 2;
    });
    await capturePng(cdp, qaDir, "collection-3-swiped");
    expect((await textOf(evalJs, cdp, "ks-deals-opened")).startsWith("Open a deal"), "the end of a swipe opens nothing", null);
    const deals = await textOf(evalJs, cdp, "ks-deals-line-1-front");
    await clickElement(cdp, findByTestId("ks-deals-delete-1"), "Delete the deal");
    await waitForCondition(cdp, "It is gone", `() => document.querySelector('[data-testid="ks-deals-line-1-front"]')?.textContent !== ${JSON.stringify(deals)}`);
    console.log("    PASS Collection list: a phone gets the list, and a swipe deletes");
  } finally {
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  }
}

/** Every cell of the sheet shows its own record, also right after the wheel has stopped. */
async function scrollSheet({ cdp, evalJs, waitForCondition, clickElement }) {
  await waitForCondition(cdp, "The sheet", () => Boolean(document.querySelector('[data-testid="ks-sheet-cell-3-1"]')));
  const at = await evalJs(cdp, `(() => {
    const body = document.querySelector('[data-testid="ks-sheet-body"]');
    body.scrollIntoView({ block: 'center' });
    window.__sheet = () => {
      const r = body.getBoundingClientRect();
      const cells = [...document.querySelectorAll('[data-testid^="ks-sheet-cell-"]')].filter((el) => {
        const c = el.getBoundingClientRect();
        return c.width > 0 && c.right > r.left && c.left < r.right && c.bottom > r.top && c.top < r.bottom;
      }).map((el) => { const [line, column] = el.dataset.testid.split('-').slice(-2).map(Number); return { line, column, text: el.textContent }; });
      const wrong = cells.filter(({ line, column, text }) => {
        const own = column === 0 ? 'ACC-' + String(line).padStart(5, '0') : column === 1 ? ['EMEA', 'APAC', 'AMER', 'LATAM', 'DACH'][line % 5] : column > 2 ? String((line * column) % 1000) : null;
        return own !== null && text !== own;
      });
      return { cells: cells.length, first: Math.min(...cells.map((c) => c.line)), last: Math.max(...cells.map((c) => c.line)), wrong: wrong.slice(0, 5), nodes: document.querySelectorAll('[data-testid="ks-sheet-root"] *').length };
    };
    // Lines that waited for a frame are gone: those on the screen follow each other, and each cell has its own text.
    window.__isSettled = () => { const s = __sheet(); return s.cells > 50 && s.wrong.length === 0 && s.last - s.first < 30; };
    const r = body.getBoundingClientRect();
    return { x: r.left + r.width * 0.6, y: r.top + r.height * 0.5 };
  })()`);
  const before = await evalJs(cdp, "__sheet()");
  for (const [name, dx, dy, steps] of [["down", 0, 600, 40], ["right", 400, 0, 10], ["diagonal", 100, 600, 20], ["up", 0, -600, 20]]) {
    const from = await evalJs(cdp, "__sheet()");
    const sent = [];
    for (let i = 0; i < steps; i++) {
      sent.push(cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: dx, deltaY: dy }));
      await new Promise((r) => setTimeout(r, 16));
    }
    await Promise.all(sent);
    await waitForCondition(cdp, `Every cell shows its own record after scrolling ${name}`, () => window.__isSettled());
    await waitForCondition(cdp, `Cells that are not needed are gone after scrolling ${name}`, `() => window.__sheet().nodes < ${before.nodes * 2}`);
    const after = await evalJs(cdp, "__sheet()");
    expect(dy === 0 || Math.abs(after.first - from.first) > 100, `the sheet scrolls ${name}`, { from, after });
  }
  await clickElement(cdp, findByTestId("ks-sheet-go-end"), "Go to the end");
  await waitForCondition(cdp, "The last record", () => {
    document.querySelector('[data-testid="ks-sheet-body"]').scrollIntoView({ block: 'center' });
    return window.__isSettled() && window.__sheet().last === 9999;
  });
  console.log(`    PASS Collection sheet: 10,000 x 50 cells with ${before.nodes} nodes, each cell shows its own record`);
}
