/**
 * The docking workspace of the kitchen sink in real Chrome, with real pointer and key input: dragging tabs to every
 * side and back, Escape, dividers, folding, maximizing, the keyboard alone, both reading directions, a narrow window,
 * and that a panel keeps its scroll position and what was typed through all of it.
 */

import { capturePng, findByTestId, setViewport } from "./helpers.mjs";

const NAV = { key: "ks-nav-layout", label: "Navigate to Layout" };

export async function runDockSuite(ctx) {
  const { cdp, evalJs, waitForCondition, clickElement, pressKey, qaDir } = ctx;
  const shot = (name) => capturePng(cdp, qaDir, `dock-${name}`);
  const js = (source) => evalJs(cdp, source);
  const check = (what, ok, seen) => {
    if (!ok) throw new Error(`Dock: ${what}: ${JSON.stringify(seen)}`);
    console.log(`    PASS Dock: ${what}`);
  };

  const frames = () => js("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");
  const rect = (id) =>
    js(`(() => {
      const el = document.querySelector('[data-testid="ks-dock${id}"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return r.width && getComputedStyle(el).visibility === "visible" ? { x: r.left, y: r.top, w: r.width, h: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2 } : null;
    })()`);
  const mouse = (type, x, y, more = {}) =>
    cdp.send("Input.dispatchMouseEvent", {
      type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...more,
    });
  const move = async (from, to) => {
    for (let step = 1; step <= 6; step++) {
      await mouse("mouseMoved", from.x + ((to.x - from.x) * step) / 6, from.y + ((to.y - from.y) * step) / 6);
    }
    await frames();
  };
  const hold = async (id) => {
    const at = await rect(id);
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.cx, y: at.cy, button: "none" });
    await mouse("mousePressed", at.cx, at.cy);
    return { x: at.cx, y: at.cy };
  };
  const letGo = async (at, more) => {
    await mouse("mouseReleased", at.x, at.y, more);
    await frames();
  };
  const key = async (key, modifiers = 0) => {
    await pressKey(cdp, { key, code: key === " " ? "Space" : key, modifiers, text: key === " " ? " " : "" });
    await frames();
  };
  const focused = () => js("document.activeElement?.dataset.testid ?? null");
  const near = (a, b, by = 1.5) => Math.abs(a - b) <= by;
  const same = (a, b) => a && b && near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h);
  const reset = async () => {
    await clickElement(cdp, findByTestId("ks-dock-reset"), "Start again");
    await toMiddle();
  };
  const toMiddle = async () => {
    await js(`document.querySelector('[data-testid="ks-dock"]').scrollIntoView({ block: "center" })`);
    await frames();
  };

  await setViewport(cdp, 1280, 900, false);
  await clickElement(cdp, findByTestId(NAV.key), NAV.label);
  await waitForCondition(cdp, "docking workspace", () => Boolean(document.querySelector('[data-testid="ks-dock-tab-1-0"]')));
  await toMiddle();
  await shot("start");

  // What every panel keeps.
  await js(`(() => {
    window.__dock = {};
    for (const [name, top] of [["inbox", 300], ["message", 180]]) {
      const el = document.querySelector('[data-testid="ks-dock-' + name + '"]');
      el.scrollTop = top;
      __dock[name] = { el, top: el.scrollTop };
    }
  })()`);
  const kept = async (after) => {
    const seen = await js(`Object.entries(__dock).map(([name, { el, top }]) => ({
      name, same: document.querySelector('[data-testid="ks-dock-' + name + '"]') === el, top, now: el.scrollTop,
    }))`);
    check(`panels keep their node and scroll position after ${after}`, seen.every((p) => p.same && p.top === p.now), seen);
  };

  const room0 = await rect("");

  // To every side of the message group and back to its own, in one drag.
  const target = await rect("-panel-2-0");
  const header = await rect("-group-2");
  const zones = {
    left: { x: target.x + 12, y: target.cy },
    right: { x: target.x + target.w - 24, y: target.cy },
    top: { x: target.cx, y: target.y + 12 },
    bottom: { x: target.cx, y: target.y + target.h - 12 },
    center: { x: target.cx, y: target.cy },
    swap: { x: target.cx, y: target.y + target.h * 0.68 },
    edge: { x: room0.x + room0.w / 2, y: room0.y + room0.h - 6 },
    header: { x: header.cx, y: header.cy },
  };
  let at = await hold("-tab-3-0");
  for (const [name, place] of Object.entries(zones)) {
    await move(at, place);
    at = place;
    check(`a preview for ${name}`, Boolean(await rect("-drop-preview")), null);
    await shot(`preview-${name}`);
  }
  const home = await rect("-tab-3-0");
  await move(at, { x: home.cx, y: home.cy });
  check("no preview back at home", !(await rect("-drop-preview")), null);
  await letGo({ x: home.cx, y: home.cy });
  check("nothing has moved", Boolean(await rect("-tab-3-0")) && !(await rect("-tab-4-0")), null);

  // Escape during a drag.
  at = await hold("-tab-3-0");
  await move(at, zones.left);
  await key("Escape");
  check("Escape hides the preview", !(await rect("-drop-preview")), await focused());
  await move(zones.left, zones.right);
  check("the drag stays over", !(await rect("-drop-preview")), null);
  await letGo(zones.right);
  check("Escape leaves the layout", !(await rect("-tab-4-0")), null);

  // The preview is where the panel then is.
  at = await hold("-tab-3-0");
  await move(at, zones.right);
  const preview = await rect("-drop-preview");
  await letGo(zones.right);
  const [chrome, body] = [await rect("-group-4"), await rect("-panel-4-0")];
  const landed = chrome && body && { x: chrome.x, y: chrome.y, w: chrome.w, h: chrome.h + body.h };
  check("the panel is where the preview was", same(preview, landed), { preview, landed });
  await shot("dropped-right");
  await kept("a move");

  // Two panels change places.
  await reset();
  at = await hold("-tab-3-0");
  await move(at, zones.swap);
  const [swapMiddle, swapBelow] = [await rect("-drop-middle"), await rect("-drop-below-middle")];
  check("both choices are on the screen", swapMiddle && swapBelow && near(swapMiddle.y + swapMiddle.h, swapBelow.y), { swapMiddle, swapBelow });
  await letGo(zones.swap);
  const titles = await js(`["2-0", "3-0"].map((at) => document.querySelector('[data-testid="ks-dock-tab-' + at + '"]').textContent)`);
  check("they have changed places", titles[0].includes("Notes") && titles[1].includes("Message"), titles);
  await shot("swapped");
  await kept("a swap");

  // Without tabs, a header swaps as well.
  await reset();
  await clickElement(cdp, findByTestId("ks-dock-swap"), "Swap only");
  await toMiddle();
  at = await hold("-tab-3-0");
  const title = await rect("-group-2");
  const overHeader = { x: title.x + title.w - 120, y: title.cy };
  await move(at, overHeader);
  check("one choice, and no place for another", Boolean(await rect("-drop-preview")) && !(await rect("-drop-below-middle")), null);
  await shot("swap-only");
  await letGo(overHeader);
  check("a header swaps", Boolean(await rect("-tab-2-2")) && !(await rect("-tab-2-3")), null);
  await clickElement(cdp, findByTestId("ks-dock-swap"), "Tabs again");

  // The whole side of the dock, also a little outside of it.
  await reset();
  at = await hold("-tab-3-0");
  const below = { x: room0.x + room0.w / 2, y: room0.y + room0.h + 12 };
  await move(at, below);
  const whole = await rect("-drop-preview");
  check("the edge of the dock is the whole side", near(whole.w, room0.w, 3), { whole, room0 });
  await letGo(below);
  const edgePanel = await rect("-panel-4-0");
  check("and the panel gets it", edgePanel && near(edgePanel.w, whole.w, 3) && near(edgePanel.y + edgePanel.h, whole.y + whole.h, 3), { edgePanel, whole });
  await shot("dropped-edge");
  await kept("a move to the edge");

  // The layout changes under a pointer that rests: the target is what is under it now.
  await reset();
  const wideMessage = await rect("-panel-2-0");
  const across = (part) => ({ x: wideMessage.x + wideMessage.w * part, y: wideMessage.cy });
  at = await hold("-tab-3-0");
  await move(at, across(0.3));
  await move(across(0.3), across(0.7));
  await js(`document.querySelector('[data-testid="ks-dock-collapse-1"]').click()`);
  await frames();
  const resting = await rect("-drop-preview");
  await mouse("mouseMoved", across(0.7).x + 1, across(0.7).y);
  await frames();
  const nudged = await rect("-drop-preview");
  check("a resting pointer aims at what is under it", same(resting, nudged) && resting.w < wideMessage.w, { resting, nudged });
  await key("Escape");
  await letGo(across(0.7));
  await reset();

  // Dividers.
  const before = await rect("-divider-1");
  at = await hold("-divider-1");
  await move(at, { x: at.x + 90, y: at.y });
  check("a divider follows the pointer", near((await rect("-divider-1")).x, before.x + 90, 2), { before, now: await rect("-divider-1") });
  await key("Escape");
  check("Escape puts it back", near((await rect("-divider-1")).x, before.x), null);
  await letGo({ x: at.x + 90, y: at.y });
  const dock = await rect("");
  const quarter = dock.x + (dock.w - 6) * 0.5;
  at = await hold("-divider-1");
  await move(at, { x: quarter + 3 + 5, y: at.y });
  await letGo({ x: quarter + 3 + 5, y: at.y });
  check("it snaps to a half within 8 pixels", near((await rect("-divider-1")).x, quarter), { x: (await rect("-divider-1")).x, quarter });
  at = await hold("-divider-1");
  await move(at, { x: at.x + 5, y: at.y });
  await letGo({ x: at.x + 5, y: at.y }, { modifiers: 1 });
  check("not with Alt", near((await rect("-divider-1")).x, quarter + 5), { x: (await rect("-divider-1")).x, quarter });
  await new Promise((r) => setTimeout(r, 600));
  const bar = await rect("-divider-1");
  for (const clickCount of [1, 2]) {
    await mouse("mousePressed", bar.cx, bar.cy, { clickCount });
    await mouse("mouseReleased", bar.cx, bar.cy, { clickCount });
  }
  await frames();
  check("a double click brings back the first ratio", near((await rect("-divider-1")).x, before.x), { before, now: await rect("-divider-1") });

  // Folding by a drag, and the way back in the same drag.
  at = await hold("-divider-1");
  await move(at, { x: dock.x + 60, y: at.y });
  check("it folds below the threshold", near((await rect("-group-1")).w, 44) && !(await rect("-panel-1-0")), await rect("-group-1"));
  await shot("folded");
  await move({ x: dock.x + 60, y: at.y }, { x: dock.x + 250, y: at.y });
  check("and opens on the way back", Boolean(await rect("-panel-1-0")), null);
  await move({ x: dock.x + 250, y: at.y }, { x: dock.x + 60, y: at.y });
  await letGo({ x: dock.x + 60, y: at.y });
  await clickElement(cdp, findByTestId("ks-dock-spine-1"), "Open the spine");
  await frames();
  check("a spine opens with the size it had", near((await rect("-divider-1")).x, before.x), null);
  check("the focus goes to the tab", (await focused()) === "ks-dock-tab-1-0", await focused());
  await kept("folding");

  // A lying spine and an upright one inside the other.
  await reset();
  await clickElement(cdp, findByTestId("ks-dock-collapse-3"), "Fold the notes");
  await frames();
  check("a group below another folds to a lying spine", near((await rect("-group-3")).h, 44), await rect("-group-3"));
  await shot("folded-column");
  await clickElement(cdp, findByTestId("ks-dock-collapse-2"), "Fold the message too");
  await frames();
  check("a column folded as a whole is one spine wide", near((await rect("-group-2")).w, 44) && near((await rect("-group-3")).w, 44), await rect("-group-2"));
  await shot("folded-side");
  await clickElement(cdp, findByTestId("ks-dock-collapse-1"), "Fold all");
  await frames();
  await shot("folded-all");
  check("spines do not grow", near((await rect("-group-1")).w, 44) && near((await rect("-group-2")).w, 44), await rect("-group-1"));
  await reset();
  await kept("folding everything and starting again");

  // Maximize.
  await clickElement(cdp, findByTestId("ks-dock-maximize-2"), "Maximize");
  await frames();
  await shot("maximized");
  check("a maximized group has it all", near((await rect("-group-2")).w, dock.w) && !(await rect("-group-1")), await rect("-group-2"));
  await clickElement(cdp, findByTestId("ks-dock-maximize-2"), "Restore");
  await frames();
  await kept("maximizing");

  // Tabs, and a text that is being written.
  await clickElement(cdp, findByTestId("ks-dock-tab-2-1"), "The draft");
  await waitForCondition(cdp, "draft", () => document.querySelector('[data-testid="ks-dock-panel-2-1"] input')?.checkVisibility({ visibilityProperty: true }));
  await js(`(() => {
    const input = document.querySelector('[data-testid="ks-dock-panel-2-1"] input');
    input.focus();
    input.setSelectionRange(4, 4);
    __dock.input = { el: input, top: 0 };
  })()`);
  await cdp.send("Input.insertText", { text: " est" });
  await clickElement(cdp, findByTestId("ks-dock-tab-2-2"), "The attachments");
  await clickElement(cdp, findByTestId("ks-dock-tab-2-1"), "The draft again");
  await frames();
  const draft = await js(`(() => { const { el } = __dock.input; delete __dock.input; return { live: el.isConnected, value: el.value, at: el.selectionStart }; })()`);
  check("a text keeps its caret", draft.live && draft.value === "Dear est Ines," && draft.at === 8, draft);
  await clickElement(cdp, findByTestId("ks-dock-tab-2-0"), "The message");
  await frames();
  await kept("switching tabs");

  // The keyboard alone.
  await reset();
  await js(`document.querySelector('[data-testid="ks-dock-tab-2-0"]').focus()`);
  await key("ArrowRight");
  check("arrows go through the tabs", (await focused()) === "ks-dock-tab-2-1", await focused());
  await key(" ");
  check("Space lifts the panel", Boolean(await rect("-drop-preview")), await focused());
  await key("ArrowLeft");
  await shot("keyboard");
  await key("Escape");
  check("Escape lets go", !(await rect("-drop-preview")), null);
  await key(" ");
  await key("Tab");
  await key("ArrowDown");
  check("below the middle is the swap", Boolean(await rect("-drop-below-middle")), null);
  await key("ArrowDown");
  const place = await rect("-drop-preview");
  await key("Enter");
  const moved = await focused();
  check("Enter drops it, and the focus goes along", place && !(await rect("-drop-preview")) && moved === "ks-dock-tab-4-0", moved);
  await js(`document.querySelector('[data-testid="ks-dock-divider-1"]').focus()`);
  const bar0 = await rect("-divider-1");
  await key("ArrowRight");
  check("an arrow moves a divider by 16 pixels", near((await rect("-divider-1")).x, bar0.x + 16), { bar0, now: await rect("-divider-1") });
  await key("ArrowRight", 8);
  check("with Shift by 64", near((await rect("-divider-1")).x, bar0.x + 80), { bar0, now: await rect("-divider-1") });
  await key("Enter");
  check("Enter folds the smaller side", near((await rect("-group-1")).w, 44) && (await focused()) === "ks-dock-divider-1", await rect("-group-1"));
  await key(" ");
  check("Space opens it with the size it had", near((await rect("-divider-1")).x, bar0.x + 80), await rect("-divider-1"));
  await key("End");
  check("End goes to the limit", (await rect("-divider-1")).x > bar0.x + 200, await rect("-divider-1"));
  await shot("divider-focus");
  await key("Delete");
  check("Delete brings it back", near((await rect("-divider-1")).x, bar0.x), null);

  // Each request for the focus arrives, also the fourth one round three tabs.
  await reset();
  await js(`document.querySelector('[data-testid="ks-dock-tab-2-0"]').focus()`);
  const round = [];
  for (let step = 0; step < 7; step++) {
    await key("ArrowRight");
    round.push((await focused()).at(-1));
  }
  check("the focus goes round three tabs", round.join("") === "1201201", round);

  // The last tab beside a folded group closes: the focus goes to the spine, and stays where people then put it.
  await reset();
  await clickElement(cdp, findByTestId("ks-dock-collapse-1"), "Fold the inbox");
  await clickElement(cdp, findByTestId("ks-dock-close-3-1"), "Close a tab");
  await clickElement(cdp, findByTestId("ks-dock-close-3-0"), "Close the last tab of the group");
  await frames();
  check("a close beside a spine gives it the focus", (await focused()) === "ks-dock-spine-1", await focused());
  await js(`document.querySelector('[data-testid="ks-dock-panel-2-0"]').focus()`);
  const split = await js(`document.querySelector('[data-slot="dock-divider"]').dataset.testid`);
  at = await hold(split.replace("ks-dock", ""));
  await move(at, { x: at.x + 300, y: at.y });
  check("a group that opens steals no focus", Boolean(await rect("-panel-1-0")) && (await focused()) !== "ks-dock-tab-1-0", await focused());
  await letGo({ x: at.x + 300, y: at.y });

  // Without headers, the panel itself takes the focus of its spine.
  await reset();
  await clickElement(cdp, findByTestId("ks-dock-mode-2"), "No headers");
  await toMiddle();
  at = await hold("-divider-1");
  await move(at, { x: room0.x + 40, y: at.y });
  await letGo({ x: room0.x + 40, y: at.y });
  await js(`document.querySelector('[data-testid="ks-dock-spine-1"]').focus()`);
  await key("Enter");
  check("a spine without headers gives the focus to the panel", (await focused()) === "ks-dock-panel-1-0", await focused());
  await clickElement(cdp, findByTestId("ks-dock-mode-0"), "Tabs");

  // The window gets smaller while a panel is lifted.
  await reset();
  await js(`document.querySelector('[data-testid="ks-dock-tab-3-0"]').focus()`);
  await key(" ");
  const wide = await rect("-drop-preview");
  await setViewport(cdp, 700, 900, false);
  await waitForCondition(cdp, "the smaller dock", `() => document.querySelector('[data-testid="ks-dock"]').getBoundingClientRect().width < ${room0.w - 100}`);
  await toMiddle();
  const small = await rect("-drop-preview");
  await shot("resized");
  await key("Enter");
  const landing = (await focused()).replace("ks-dock-tab", "").replace(/-\d+$/, "");
  const [top, under] = [await rect(`-group${landing}`), await js(`(() => {
    const r = [...document.querySelectorAll('[data-testid^="ks-dock-panel${landing}-"]')]
      .find((el) => getComputedStyle(el).visibility === "visible").getBoundingClientRect();
    return { h: r.height };
  })()`)];
  const place2 = { x: top.x, y: top.y, w: top.w, h: top.h + under.h };
  check("the preview follows the size of the dock", small.w < wide.w && same(small, place2), { wide, small, place2 });
  await setViewport(cdp, 1280, 900, false);
  await waitForCondition(cdp, "the wide dock", `() => document.querySelector('[data-testid="ks-dock"]').getBoundingClientRect().width > ${room0.w - 2}`);

  // Right to left.
  await reset();
  await clickElement(cdp, findByTestId("ks-dock-rtl"), "Right to left");
  await toMiddle();
  const [inbox, room] = [await rect("-panel-1-0"), await rect("")];
  check("the first group is on the right", near(inbox.x + inbox.w, room.x + room.w, 3), inbox);
  await shot("rtl");
  at = await hold("-tab-3-1");
  const edge = { x: inbox.x + 12, y: inbox.cy };
  await move(at, edge);
  const rtl = await rect("-drop-preview");
  await shot("rtl-preview");
  check("left is where people see it", rtl && near(rtl.x, inbox.x, 3), { rtl, inbox });
  await letGo(edge);
  await reset();
  await clickElement(cdp, findByTestId("ks-dock-collapse-1"), "Fold on the right");
  await frames();
  await shot("rtl-folded");
  await clickElement(cdp, findByTestId("ks-dock-rtl"), "Left to right");
  await reset();

  // Header modes, light, narrow, and a finger.
  for (const [mode, name] of [[1, "titles"], [2, "no-headers"], [0, "tabs"]]) {
    await clickElement(cdp, findByTestId(`ks-dock-mode-${mode}`), name);
    await toMiddle();
    await shot(name);
  }
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value: "reduce" }],
  });
  const surface = () => js(`getComputedStyle(document.querySelector('[data-testid="ks-dock"]')).backgroundColor`);
  const theme = async (mode) => {
    await clickElement(cdp, findByTestId("ks-workbench-toggle"), "Open the workbench");
    await waitForCondition(cdp, "themes", () => Boolean(document.querySelector('[data-testid="ks-theme-mode-light"]')));
    await clickElement(cdp, findByTestId(`ks-theme-mode-${mode}`), mode);
    await clickElement(cdp, findByTestId("ks-workbench-toggle"), "Close the workbench");
    await frames();
  };
  await theme("dark");
  const dark = await surface();
  await theme("light");
  check("the dock follows the theme", (await surface()) !== dark, dark);
  await toMiddle();
  at = await hold("-tab-3-0");
  await move(at, zones.left);
  await shot("light-preview");
  await key("Escape");
  await letGo(zones.left);
  await setViewport(cdp, 390, 844, true);
  await toMiddle();
  await shot("narrow");
  const outside = await js(`(() => {
    const box = document.querySelector('[data-testid="ks-dock"]').getBoundingClientRect();
    return [...document.querySelectorAll('[data-slot="dock-panel"], [data-slot="dock-group"], [data-slot="dock-divider"]')]
      .filter((el) => getComputedStyle(el).visibility === "visible")
      .map((el) => [el.dataset.testid, el.getBoundingClientRect()])
      .filter(([, r]) => r.width && (r.left < box.left - 1 || r.right > box.right + 1 || r.bottom > box.bottom + 1))
      .map(([id]) => id);
  })()`);
  check("everything fits into a narrow window", outside.length === 0, outside);
  const tab = await rect("-tab-3-0");
  const message = await rect("-panel-2-0");
  const touches = (type, ...points) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
  const touch = (type, x, y) => touches(type, ...(type === "touchEnd" ? [] : [[x, y]]));
  await touch("touchStart", tab.cx, tab.cy);
  for (let step = 1; step <= 8; step++) {
    await touch("touchMove", tab.cx, tab.cy + ((message.y + 20 - tab.cy) * step) / 8);
  }
  await frames();
  await shot("finger");
  check("a finger takes a tab out of the row", Boolean(await rect("-drop-preview")), null);
  const other = await rect("-tab-1-0");
  const first = [tab.cx, message.y + 20];
  await touches("touchStart", first, [other.cx, other.cy]);
  await touches("touchMove", [first[0], first[1] + 4], [other.cx, other.cy]);
  await frames();
  const lifted = await js(`[...document.querySelectorAll('[role="tab"][data-testid^="ks-dock-"]')].filter((el) => getComputedStyle(el).opacity < 1).map((el) => el.dataset.testid)`);
  check("a second finger on another tab takes nothing", lifted.join() === "ks-dock-tab-3-0", lifted);
  await touch("touchEnd");
  await frames();
  check("and drops it", Boolean(await rect("-tab-4-0")), null);
  await setViewport(cdp, 1280, 900, false);
  await theme("system");
  await cdp.send("Emulation.setEmulatedMedia", { features: [] });
}
