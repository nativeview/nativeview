import { pressKey } from "../helpers.mjs";
import { capturePng, findByTestId, setViewport } from "./helpers.mjs";

const HOLD_MS = 650; // LONG_PRESS_MS plus a margin
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The two menus the card can present: what they are made of differs, how they feel must not. */
const MODES = {
  native: {
    menu: "[data-nv-cm-stack]",
    row: ".nv-cm-item",
    rows: ["Mute thread", "Delete"],
    ready: () => document.querySelector('[data-testid="ks-cm-trigger"]')?.hasAttribute("data-nv-context-menu"),
  },
  // The web default: framework nodes the app mounts for its `ContextMenu` event.
  custom: {
    menu: '[data-slot="context-menu-stack"]',
    row: '[role^="menuitem"]',
    rows: ["Copy link", "Delete"],
    ready: () => !document.querySelector('[data-testid="ks-cm-trigger"]')?.hasAttribute("data-nv-context-menu"),
  },
};

/**
 * Hold -> drag -> release over the Overlays section's context menu with real touch and mouse
 * input: one press or action per release, highlights from the app's `:active` rules and the menu's
 * own row focus, and nothing at all from a still finger, a cancel, or a second finger.
 */
export async function runContextMenuScrubSuite(ctx) {
  const { cdp, evalJs, waitForCondition, clickElement } = ctx;
  const alreadyMounted = await evalJs(cdp, `Boolean(document.querySelector('[data-testid="ks-cm-trigger"]'))`);
  if (!alreadyMounted) {
    await clickElement(cdp, findByTestId("ks-nav-overlays"), "Navigate to Overlays");
  }
  await waitForCondition(cdp, "context menu card mounted", () => Boolean(document.querySelector('[data-testid="ks-cm-trigger"]')));
  await evalJs(cdp, `(() => {
    window.__scrubCancels = 0; window.__scrubScrolls = 0; window.__scrubVibrations = [];
    addEventListener('pointercancel', () => { window.__scrubCancels += 1; }, true);
    addEventListener('scroll', () => { window.__scrubScrolls += 1; }, true);
    Object.defineProperty(navigator, 'vibrate', { configurable: true, value: (p) => { window.__scrubVibrations.push(p); return true; } });
  })()`);
  for (const [name, mode] of Object.entries(MODES)) {
    await clickElement(cdp, findByTestId(`ks-cm-mode-option-${name}`), `Present the ${name} context menu`);
    await waitForCondition(cdp, `${name} presentation`, mode.ready);
    try {
      await runMode(ctx, name, mode);
    } catch (e) {
      throw new Error(`[${name} menu] ${e.message}`, { cause: e });
    }
  }
}

async function runMode({ cdp, evalJs, waitForCondition, clickElement, qaDir }, name, mode) {
  const menu = JSON.stringify(mode.menu);
  const js = (source) => evalJs(cdp, source);
  const assert = (ok, message, detail) => {
    if (!ok) throw new Error(`${message}: ${JSON.stringify(detail)}`);
  };
  const touch = (type, ...points) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
  const mouse = (type, [x, y], button, buttons) =>
    cdp.send("Input.dispatchMouseEvent", { type, x, y, button, buttons, clickCount: 1 });

  const center = (finder) =>
    js(`(() => {
      const r = (${finder})?.getBoundingClientRect();
      return r && r.width > 0 ? [r.left + r.width / 2, r.top + r.height / 2] : null;
    })()`);
  const reaction = (name) => center(findByTestId(`ks-cm-react-${name}`));
  const row = (text) =>
    center(`[...document.querySelectorAll(${JSON.stringify(`${mode.menu} ${mode.row}`)})].find((b) => b.textContent.includes(${JSON.stringify(text)}))`);
  const state = () =>
    js(`(() => {
      const like = ${findByTestId("ks-cm-react-like")};
      return {
        open: Boolean(document.querySelector(${menu})),
        // A reaction toggles, so a second press would undo the first.
        liked: Boolean(${findByTestId("ks-cm-status")}?.textContent.includes('👍')),
        deleted: Boolean(${findByTestId("ks-cm-deleted")}),
        likeActive: like?.hasAttribute('data-nv-active') ?? false,
        likeWidth: like?.getBoundingClientRect().width ?? 0,
        anyActive: document.querySelectorAll('[data-nv-active]').length,
        focusedRow: document.activeElement?.closest(${JSON.stringify(mode.row)})?.textContent ?? null,
        cancels: window.__scrubCancels,
        scrolls: window.__scrubScrolls,
        vibrations: window.__scrubVibrations.length,
      };
    })()`);
  const waitOpen = (open) =>
    waitForCondition(
      cdp,
      `context menu ${open ? "open" : "closed"}`,
      `() => Boolean(document.querySelector(${menu})) === ${open}`
    );

  /** A finger resting on the trigger with the menu it opened fully presented. */
  const hold = async () => {
    const at = await js(`(async () => {
      const el = ${findByTestId("ks-cm-trigger")};
      el.scrollIntoView({ block: 'center' });
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const r = el.getBoundingClientRect();
      return [r.left + r.width / 2, r.top + r.height / 2];
    })()`);
    await js("window.__scrubCancels = 0; window.__scrubScrolls = 0; window.__scrubVibrations = []; 1");
    await touch("touchStart", at);
    await sleep(HOLD_MS);
    await waitOpen(true);
    await sleep(300); // accessory entrance
    return at;
  };
  const drag = async (from, to, steps = 6) => {
    for (let i = 1; i <= steps; i++) {
      await touch("touchMove", [from[0] + ((to[0] - from[0]) * i) / steps, from[1] + ((to[1] - from[1]) * i) / steps]);
      await sleep(16);
    }
  };
  const close = async () => {
    // A real key: a browser popover closes on nothing less.
    await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await waitOpen(false);
  };

  await setViewport(cdp, 390, 844, true);
  await waitForCondition(cdp, "mobile viewport settled to 390px", () => window.innerWidth === 390);
  await js(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  try {
    // A still finger opens the menu and activates nothing, not even through the trailing click.
    await hold();
    await touch("touchEnd");
    await sleep(120);
    let s = await state();
    assert(s.open && !s.liked && s.anyActive === 0, "Hold and release in place", s);
    await close();

    // Onto a reaction: highlighted mid-drag by its own `active:` style, one press on release.
    let from = await hold();
    const restWidth = (await state()).likeWidth;
    const like = await reaction("like");
    assert(Math.hypot(like[0] - from[0], like[1] - from[1]) > 40, "Reaction is away from the finger", { like, from });
    // Over the lifted message, which is no target, and from there straight up to the reaction: a tall
    // menu moves up, so its rows may lie under the finger where it starts.
    const message = [like[0], (await center(findByTestId("ks-cm-preview")))[1]];
    await drag(from, message);
    await js("window.__scrubVibrations = []; 1");
    await drag(message, like);
    await sleep(220);
    s = await state();
    assert(s.likeActive && s.likeWidth > restWidth * 1.15, "Reaction highlighted under the finger", { ...s, restWidth });
    assert(!s.liked && s.vibrations === 1, "Entering a target ticks once and presses nothing", s);
    assert(s.focusedRow === null, "No row stays highlighted beside the reaction", s);
    await capturePng(cdp, qaDir, `context-menu-scrub-${name}-reaction`);
    await touch("touchEnd");
    await waitOpen(false);
    await sleep(150);
    s = await state();
    assert(s.liked && s.anyActive === 0, "One press on release, highlight gone", s);
    assert(s.cancels === 0 && s.scrolls === 0, "The browser never took the gesture", s);
    assert(s.vibrations === 2, "One tick, one impact", s);

    // Onto a row, off it, and onto another one.
    from = await hold();
    const [first, second] = mode.rows;
    const mute = await row(first);
    await drag(from, mute);
    s = await state();
    assert(s.focusedRow?.includes(first), "Row highlighted under the finger", s);
    const look = await js(`(() => {
      const row = document.activeElement.closest(${JSON.stringify(mode.row)});
      const other = [...document.querySelectorAll(${JSON.stringify(`${mode.menu} ${mode.row}`)})].find((r) => r !== row);
      const [a, b] = [row, other].map((el) => getComputedStyle(el));
      return { outline: a.outlineStyle, highlight: a.backgroundColor, rest: b.backgroundColor };
    })()`);
    assert(look.outline === "none" && look.highlight !== look.rest, "The highlight is the row's background, not a ring", look);
    await capturePng(cdp, qaDir, `context-menu-scrub-${name}-row`);
    const del = await row(second);
    await drag(mute, del);
    s = await state();
    assert(s.focusedRow?.includes(second), "Highlight follows the finger", s);
    await touch("touchEnd");
    await waitOpen(false);
    s = await state();
    assert(s.deleted, "Row action ran", s);
    await clickElement(cdp, findByTestId("ks-cm-undo"), "Undo the deletion");
    await waitForCondition(cdp, "message restored", () => Boolean(document.querySelector('[data-testid="ks-cm-trigger"]')));

    // Released on nothing, cancelled, and joined by a second finger: no press, no trace.
    const endings = {
      "Release on the backdrop": async (at) => {
        await drag(at, [8, 8]);
        await touch("touchEnd");
      },
      "Touch cancel": () => touch("touchCancel"),
      "Second finger": async (at) => {
        await touch("touchStart", at, [at[0] + 30, at[1]]);
        await touch("touchEnd");
      },
    };
    for (const [ending, end] of Object.entries(endings)) {
      const start = await hold();
      const target = await reaction("like");
      await drag(start, target);
      assert((await state()).likeActive, `${ending}: reaction highlighted first`, await state());
      await end(target);
      await sleep(150);
      s = await state();
      assert(s.open && s.liked && s.anyActive === 0, `${ending} presses nothing and keeps the menu`, s);
      await close();
    }

    // The same on a row, which the menu highlights itself.
    for (const [ending, end] of [["Touch cancel", endings["Touch cancel"]], ["Second finger", endings["Second finger"]]]) {
      const start = await hold();
      const target = await row(first);
      await drag(start, target);
      assert((await state()).focusedRow?.includes(first), `${ending}: row highlighted first`, await state());
      await end(target);
      await sleep(150);
      s = await state();
      assert(s.open && s.focusedRow === null, `${ending} takes the highlight off the row`, s);
      await close();
    }

    // A mouse that moves elsewhere is another pointer: the finger goes on.
    from = await hold();
    await drag(from, await reaction("like"));
    await js(`document.body.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse', pointerId: 77, buttons: 0 })) && 1`);
    assert((await state()).likeActive, "A stray mouse move leaves the scrub alone", await state());
    await touch("touchCancel");
    await close();

    // Dismissed mid-drag by Escape: the release that follows is spent.
    from = await hold();
    await drag(from, await reaction("like"));
    await close();
    await touch("touchEnd");
    await sleep(150);
    s = await state();
    assert(!s.open && s.liked && s.anyActive === 0, "Menu dismissed mid-drag", s);

    // Moving before the hold completes is a scroll, not a menu.
    const at = await center(findByTestId("ks-cm-trigger"));
    await touch("touchStart", at);
    await drag(at, [at[0], at[1] - 60]);
    await sleep(HOLD_MS);
    assert(!(await state()).open, "A moving finger never opens the menu", await state());
    await touch("touchEnd");
  } finally {
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await setViewport(cdp, 1280, 840, false);
  }

  // Mouse: a held primary button is no long press; a held secondary button scrubs.
  await waitForCondition(cdp, "desktop viewport settled to 1280px", () => window.innerWidth === 1280);
  const at = await js(`(async () => {
    const el = ${findByTestId("ks-cm-trigger")};
    el.scrollIntoView({ block: 'center' });
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const r = el.getBoundingClientRect();
    return [r.left + r.width / 2, r.top + r.height / 2];
  })()`);
  await mouse("mousePressed", at, "left", 1);
  await sleep(HOLD_MS);
  assert(!(await state()).open, "Held primary button opens nothing", await state());
  await mouse("mouseReleased", at, "left", 0);

  await mouse("mousePressed", at, "right", 2);
  await waitOpen(true);
  await sleep(300);
  const like = await reaction("like");
  await mouse("mouseMoved", [(at[0] + like[0]) / 2, (at[1] + like[1]) / 2], "right", 2);
  await mouse("mouseMoved", like, "right", 2);
  let s = await state();
  assert(s.likeActive, "Secondary-button drag highlights", s);
  await mouse("mouseReleased", like, "right", 0);
  await waitOpen(false);
  await sleep(150);
  s = await state();
  assert(!s.liked && s.anyActive === 0, "Secondary-button release presses once", s);
}
