/**
 * Live Chrome CDP suite for the Tier-1 Core Controls card in the Kitchen Sink Forms section
 * (`examples/kitchen-sink/src/sections/core_controls_card.rs`). Drives real CDP keyboard and
 * pointer input and asserts DOM focus, ARIA state and the card's status line:
 *
 * 1. `RadioGroup`: single roving tab stop, arrow keys select AND move DOM focus (roving
 *    tabindex focus sync), disabled options skipped, wrap-around.
 * 2. `Slider`: zero `<input>` elements ([INV:slider-no-text-input]), keyboard stepping with
 *    exact decimal output for `step=0.1`, non-dividing `step=3` reaching max and stepping back
 *    to 9, captured pointer drag continuing outside the track (capture-owner norm coords).
 * 3. `RangeSlider`: thumbs clamp against each other.
 * 4. `Select`: top-layer listbox, options never steal focus, Cyrillic typeahead, Enter commits.
 * 5. `Tooltip`: `aria-describedby` lands on the focused button ([INV:tooltip-focusable-describedby]),
 *    Escape dismisses without moving focus, disabled trigger wrapper is focusable while the
 *    disabled button has `pointer-events: none`.
 */

const KEYS = {
  ArrowUp: { code: "ArrowUp", windowsVirtualKeyCode: 38 },
  ArrowDown: { code: "ArrowDown", windowsVirtualKeyCode: 40 },
  ArrowLeft: { code: "ArrowLeft", windowsVirtualKeyCode: 37 },
  ArrowRight: { code: "ArrowRight", windowsVirtualKeyCode: 39 },
  Home: { code: "Home", windowsVirtualKeyCode: 36 },
  End: { code: "End", windowsVirtualKeyCode: 35 },
  PageUp: { code: "PageUp", windowsVirtualKeyCode: 33 },
  Enter: { code: "Enter", windowsVirtualKeyCode: 13, text: "\r" },
  Escape: { code: "Escape", windowsVirtualKeyCode: 27 },
};

export async function runCoreControlsSuite({ cdp, evalJs, waitForCondition, clickElement, pressKey }) {
  const q = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;
  const key = (name) => pressKey(cdp, { key: name, ...KEYS[name] });
  const typeChar = (ch) => pressKey(cdp, { key: ch, code: "", text: ch });
  const status = () => evalJs(cdp, `${q("ks-core-controls-status")}?.textContent || ""`);
  const activeTid = () => evalJs(cdp, `document.activeElement?.getAttribute('data-testid') || ''`);
  const waitStatus = (needle) =>
    waitForCondition(
      cdp,
      `core controls status contains ${needle}`,
      `() => (${q("ks-core-controls-status")}?.textContent || "").includes(${JSON.stringify(needle)})`
    );
  const waitFocus = (tid) =>
    waitForCondition(cdp, `focus on ${tid}`, `() => document.activeElement?.getAttribute('data-testid') === ${JSON.stringify(tid)}`);

  await waitForCondition(cdp, "core controls card mounted", `() => Boolean(${q("ks-core-controls-card")})`);
  await evalJs(cdp, `${q("ks-core-controls-card")}.scrollIntoView({ block: 'start' })`);

  // 1. RadioGroup roving focus ------------------------------------------------------------
  const radio = await evalJs(
    cdp,
    `(() => {
      const g = ${q("ks-radio")};
      const items = [...g.querySelectorAll('[role="radio"]')];
      return {
        role: g.getAttribute('role'),
        tabStops: items.filter((i) => i.getAttribute('tabindex') === '0').map((i) => i.dataset.testid),
        disabled: ${q("ks-radio-metal")}?.getAttribute('aria-disabled'),
      };
    })()`
  );
  if (radio.role !== "radiogroup" || radio.tabStops.join() !== "ks-radio-skia" || radio.disabled !== "true") {
    throw new Error(`RadioGroup initial roving state wrong: ${JSON.stringify(radio)}`);
  }
  await clickElement(cdp, q("ks-radio-skia"), "focus Skia radio");
  await waitFocus("ks-radio-skia");
  await key("ArrowDown");
  await waitStatus("backend=web");
  await waitFocus("ks-radio-web");
  await key("ArrowDown"); // skips disabled metal
  await waitStatus("backend=headless");
  await waitFocus("ks-radio-headless");
  await key("ArrowDown"); // wraps
  await waitStatus("backend=skia");
  await waitFocus("ks-radio-skia");
  await key("End");
  await waitStatus("backend=headless");
  const stops = await evalJs(
    cdp,
    `[...${q("ks-radio")}.querySelectorAll('[tabindex="0"]')].map((e) => e.dataset.testid).join()`
  );
  if (stops !== "ks-radio-headless") throw new Error(`Expected single tab stop on headless, got ${stops}`);
  console.log("    PASS RadioGroup roving tabindex + DOM focus follows arrow selection, disabled skipped");

  // 2. Sliders --------------------------------------------------------------------------
  const inputs = await evalJs(
    cdp,
    `["ks-slider-volume", "ks-slider-opacity", "ks-slider-thirds", "ks-range-price"]
      .map((t) => document.querySelector('[data-testid="' + t + '"]').querySelectorAll('input, textarea').length)`
  );
  if (inputs.some((n) => n !== 0)) throw new Error(`Sliders must own zero <input> elements: ${inputs}`);
  const thumb = await evalJs(
    cdp,
    `(() => { const t = ${q("ks-slider-volume-thumb")}; return ['role','aria-valuemin','aria-valuemax','aria-valuenow','aria-orientation'].map((a) => t.getAttribute(a)); })()`
  );
  if (thumb.join() !== "slider,0,100,40,horizontal") throw new Error(`Volume thumb ARIA wrong: ${thumb}`);

  await clickElement(cdp, q("ks-slider-opacity-thumb"), "focus opacity thumb");
  await waitFocus("ks-slider-opacity-thumb");
  await key("End");
  await waitStatus("opacity=1 ");
  for (let i = 0; i < 7; i += 1) await key("ArrowLeft");
  await waitStatus("opacity=0.3 ");
  if ((await status()).match(/opacity=0\.3\d/)) throw new Error(`Float drift in opacity: ${await status()}`);

  await clickElement(cdp, q("ks-slider-thirds-thumb"), "focus thirds thumb");
  await key("End");
  await waitStatus("thirds=10 ");
  await key("ArrowLeft");
  await waitStatus("thirds=9 ");
  await key("Home");
  await waitStatus("thirds=0 ");
  await key("PageUp");
  await waitStatus("thirds=10 ");

  // Captured drag: press at 25% of the volume track, move far beyond its right edge, release.
  const track = await evalJs(
    cdp,
    `(() => { const r = ${q("ks-slider-volume-track")}.getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2, w: r.width }; })()`
  );
  const mouse = (type, x, buttons) =>
    cdp.send("Input.dispatchMouseEvent", { type, x, y: track.y, button: "left", buttons, clickCount: 1 });
  await mouse("mouseMoved", track.x + track.w * 0.25, 0);
  await mouse("mousePressed", track.x + track.w * 0.25, 1);
  await waitStatus("volume=25 ");
  await mouse("mouseMoved", track.x + track.w * 0.6, 1);
  await waitStatus("volume=60 ");
  await mouse("mouseMoved", track.x + track.w + 400, 1);
  await waitStatus("volume=100 ");
  await mouse("mouseReleased", track.x + track.w + 400, 0);
  await mouse("mouseMoved", track.x, 0);
  await new Promise((r) => setTimeout(r, 100));
  if (!(await status()).includes("volume=100 ")) throw new Error(`Hover after release changed volume: ${await status()}`);
  console.log("    PASS Slider keyboard stepping (0.1 exact, step=3 -> 10 -> 9), captured outside-track drag, 0 <input>");

  // 3. RangeSlider clamps ---------------------------------------------------------------
  await clickElement(cdp, q("ks-range-price-low"), "focus range low thumb");
  await key("End");
  await waitStatus("price=800-800");
  await clickElement(cdp, q("ks-range-price-high"), "focus range high thumb");
  await key("Home");
  await waitStatus("price=800-800");
  await key("End");
  await waitStatus("price=800-1000");
  console.log("    PASS RangeSlider thumbs clamp against each other");

  // 4. Select ---------------------------------------------------------------------------
  await clickElement(cdp, q("ks-select-lang-trigger"), "open Select");
  await waitForCondition(
    cdp,
    "Select listbox open in top layer",
    `() => Boolean(${q("ks-select-lang-listbox")}?.matches(':popover-open'))`
  );
  await waitFocus("ks-select-lang-trigger");
  const trig = await evalJs(
    cdp,
    `(() => { const t = ${q("ks-select-lang-trigger")}; return [t.getAttribute('role'), t.getAttribute('aria-haspopup'), t.getAttribute('aria-expanded')]; })()`
  );
  if (trig.join() !== "combobox,listbox,true") throw new Error(`Select trigger ARIA wrong: ${trig}`);
  await typeChar("р");
  await waitForCondition(
    cdp,
    "Cyrillic typeahead highlights Русский",
    `() => ${q("ks-select-lang-trigger")}?.getAttribute('aria-activedescendant') === 'ks-select-lang-option-ru'`
  );
  await key("Enter");
  await waitStatus("lang=ru ");
  await waitFocus("ks-select-lang-trigger");
  await waitForCondition(cdp, "Select listbox closed", `() => !${q("ks-select-lang-listbox")}?.matches(':popover-open')`);
  // Pointer pick: options are tabindex=-1, focus stays on the trigger.
  await clickElement(cdp, q("ks-select-lang-trigger"), "reopen Select");
  await waitForCondition(cdp, "Select reopened", `() => Boolean(${q("ks-select-lang-listbox")}?.matches(':popover-open'))`);
  await clickElement(cdp, q("ks-select-lang-option-el"), "pick Greek");
  await waitStatus("lang=el ");
  await waitFocus("ks-select-lang-trigger");
  console.log("    PASS Select top-layer listbox, Cyrillic typeahead, Enter/pointer commit keep trigger focus");

  // 5. Tooltip --------------------------------------------------------------------------
  await clickElement(cdp, q("ks-tooltip-copy-btn"), "focus tooltip trigger button");
  await waitFocus("ks-tooltip-copy-btn");
  await waitStatus("copies=1");
  // A pointer press dismisses the tooltip; keyboard (programmatic) focus opens it immediately.
  await evalJs(cdp, `(() => { const b = ${q("ks-tooltip-copy-btn")}; b.blur(); b.focus(); })()`);
  await waitForCondition(
    cdp,
    "tooltip describes the focused button",
    `() => (${q("ks-tooltip-copy-btn")}?.getAttribute('aria-describedby') || '').split(' ').includes('ks-tooltip-copy-bubble')
      && document.getElementById('ks-tooltip-copy-bubble')?.getAttribute('role') === 'tooltip'`
  );
  await key("Escape");
  await waitForCondition(
    cdp,
    "Escape dismisses tooltip",
    `() => !(${q("ks-tooltip-copy-btn")}?.getAttribute('aria-describedby') || '').includes('ks-tooltip-copy-bubble')`
  );
  if ((await activeTid()) !== "ks-tooltip-copy-btn") throw new Error(`Escape moved focus to ${await activeTid()}`);
  const off = await evalJs(
    cdp,
    `(() => ({
      wrapperTab: ${q("ks-tooltip-sync-trigger")}?.getAttribute('tabindex'),
      btnPe: getComputedStyle(${q("ks-tooltip-sync-btn")}).pointerEvents,
    }))()`
  );
  if (off.wrapperTab !== "0" || off.btnPe !== "none") throw new Error(`Disabled tooltip trigger wrong: ${JSON.stringify(off)}`);
  await evalJs(cdp, `${q("ks-tooltip-sync-trigger")}.focus()`);
  await waitForCondition(
    cdp,
    "disabled-trigger wrapper is described by its tooltip",
    `() => ${q("ks-tooltip-sync-trigger")}?.getAttribute('aria-describedby') === 'ks-tooltip-sync-bubble'`
  );
  console.log("    PASS Tooltip aria-describedby on focused control, Escape keeps focus, disabled trigger wrapper");
}
