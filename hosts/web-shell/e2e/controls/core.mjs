/**
 * Live Chrome CDP suite for the Tier-1 Core Controls card in the Kitchen Sink Forms section
 * (`examples/kitchen-sink/src/sections/core_controls_card.rs`). Drives real CDP keyboard and
 * pointer input and asserts DOM focus, ARIA state and the card's status line:
 *
 * 0. Tri-state `Checkbox`: `aria-checked="mixed"`, Space activates to checked, then unchecked.
 * 1. `RadioGroup`: single roving tab stop, arrow keys select AND move DOM focus (roving
 *    tabindex focus sync), disabled options skipped, wrap-around.
 * 2. `Slider`: zero `<input>` elements ([INV:slider-no-text-input]), keyboard stepping with
 *    exact decimal output for `step=0.1`, non-dividing `step=3` reaching max and stepping back
 *    to 9, captured pointer drag continuing outside the track (capture-owner norm coords),
 *    bottom-up vertical and mirrored RTL keyboard + pointer mapping.
 * 3. `RangeSlider`: thumbs clamp against each other; a press on stacked thumbs moves the thumb
 *    the drag heads toward.
 * 4. `Select`: top-layer listbox, options never steal focus, Cyrillic typeahead, Enter commits,
 *    a second trigger press closes (no light-dismiss reopen), Escape inside a modal `Dialog`
 *    closes only the listbox.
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
  " ": { code: "Space", windowsVirtualKeyCode: 32, text: " " },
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

  const focusTid = async (tid) => {
    await evalJs(cdp, `${q(tid)}.focus()`);
    await waitFocus(tid);
  };
  const attrs = (tid, names) =>
    evalJs(cdp, `(() => { const e = ${q(tid)}; return ${JSON.stringify(names)}.map((a) => e?.getAttribute(a)); })()`);
  const rect = (tid) =>
    evalJs(cdp, `(() => { const r = ${q(tid)}.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
  // Target the nearest CSS pixel. Chromium truncates fractional mouse coordinates,
  // which can put a click one step off on a short track with a fractional origin.
  const mouseAt = (type, x, y, buttons) =>
    cdp.send("Input.dispatchMouseEvent", { type, x: Math.round(x), y: Math.round(y), button: "left", buttons, clickCount: 1 });
  const isOpen = (tid) => `Boolean(${q(tid)}?.matches(':popover-open'))`;

  await waitForCondition(cdp, "core controls card mounted", `() => Boolean(${q("ks-core-controls-card")})`);
  await evalJs(cdp, `${q("ks-core-controls-card")}.scrollIntoView({ block: 'start' })`);

  // 0. Tri-state Checkbox -----------------------------------------------------------------
  const mixed = await attrs("ks-checkbox-all", ["role", "aria-checked"]);
  if (mixed.join() !== "checkbox,mixed") throw new Error(`Tri-state checkbox ARIA wrong: ${mixed}`);
  await focusTid("ks-checkbox-all");
  await key(" ");
  await waitStatus("all=on ");
  await waitForCondition(cdp, "checkbox checked", `() => ${q("ks-checkbox-all")}?.getAttribute('aria-checked') === 'true'`);
  await key(" ");
  await waitStatus("all=off ");
  console.log("    PASS Checkbox mixed -> Space -> checked -> Space -> unchecked");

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
  const ariaNames = ["role", "aria-valuemin", "aria-valuemax", "aria-valuenow", "aria-orientation"];
  const vol = await attrs("ks-slider-volume-track", ariaNames);
  if (vol.join() !== "slider,0,100,40,horizontal") throw new Error(`Volume slider ARIA wrong: ${vol}`);
  const thumbRole = await evalJs(cdp, `${q("ks-slider-volume-thumb")}?.getAttribute('role') || ''`);
  if (thumbRole) throw new Error(`Visual thumb must carry no role, got ${thumbRole}`);

  await focusTid("ks-slider-opacity-track");
  await key("End");
  await waitStatus("opacity=1 ");
  for (let i = 0; i < 7; i += 1) await key("ArrowLeft");
  await waitStatus("opacity=0.3 ");
  if ((await status()).match(/opacity=0\.3\d/)) throw new Error(`Float drift in opacity: ${await status()}`);

  await focusTid("ks-slider-thirds-track");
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
  const mouse = (type, x, buttons) => mouseAt(type, x, track.y, buttons);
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

  // Vertical: bottom-up keyboard and pointer mapping.
  const vert = await attrs("ks-slider-vertical-track", ariaNames);
  if (vert.join() !== "slider,0,100,50,vertical") throw new Error(`Vertical slider ARIA wrong: ${vert}`);
  await focusTid("ks-slider-vertical-track");
  await key("ArrowUp");
  await waitStatus("vertical=51 ");
  await key("ArrowLeft");
  await waitStatus("vertical=50 ");
  const vr = await rect("ks-slider-vertical-track");
  await mouseAt("mouseMoved", vr.x + vr.w / 2, vr.y + vr.h * 0.1, 0);
  await mouseAt("mousePressed", vr.x + vr.w / 2, vr.y + vr.h * 0.1, 1);
  await mouseAt("mouseReleased", vr.x + vr.w / 2, vr.y + vr.h * 0.1, 0);
  await waitStatus("vertical=90 ");
  // RTL: ArrowRight decreases, the minimum sits at the right edge.
  await focusTid("ks-slider-rtl-track");
  await key("ArrowRight");
  await waitStatus("rtl=29 ");
  await key("ArrowLeft");
  await key("ArrowLeft");
  await waitStatus("rtl=31 ");
  const rr = await rect("ks-slider-rtl-track");
  await mouseAt("mouseMoved", rr.x + rr.w * 0.25, rr.y + rr.h / 2, 0);
  await mouseAt("mousePressed", rr.x + rr.w * 0.25, rr.y + rr.h / 2, 1);
  await mouseAt("mouseReleased", rr.x + rr.w * 0.25, rr.y + rr.h / 2, 0);
  await waitStatus("rtl=75 ");
  console.log("    PASS Slider vertical (bottom-up) and RTL (mirrored) keyboard + pointer mapping");

  // 3. RangeSlider clamps ---------------------------------------------------------------
  await focusTid("ks-range-price-low");
  await key("End");
  await waitStatus("price=800-800");
  await focusTid("ks-range-price-high");
  await key("Home");
  await waitStatus("price=800-800");
  // Stacked thumbs: a press then a drag toward the minimum moves the low thumb.
  const st = await rect("ks-range-price-high");
  const tr = await rect("ks-range-price-track");
  const sx = st.x + st.w / 2;
  const sy = st.y + st.h / 2;
  await mouseAt("mouseMoved", sx, sy, 0);
  await mouseAt("mousePressed", sx, sy, 1);
  await mouseAt("mouseMoved", tr.x + tr.w * 0.5, sy, 1);
  await mouseAt("mouseReleased", tr.x + tr.w * 0.5, sy, 0);
  await waitStatus("price=500-800");
  await focusTid("ks-range-price-high");
  await key("End");
  await waitStatus("price=500-1000");
  console.log("    PASS RangeSlider thumbs clamp; stacked press follows the drag direction");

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
    `() => ${q("ks-select-lang-trigger")}?.getAttribute('aria-activedescendant') === 'ks-select-lang-opt2'`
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
  // A second trigger press closes: the trigger is the popover's invoker, so light dismiss must
  // not close it first and let the press reopen it.
  await clickElement(cdp, q("ks-select-lang-trigger"), "open Select for toggle");
  await waitForCondition(cdp, "Select open for toggle", `() => ${isOpen("ks-select-lang-listbox")}`);
  await clickElement(cdp, q("ks-select-lang-trigger"), "toggle Select closed");
  await waitForCondition(cdp, "trigger press closes Select", `() => !${isOpen("ks-select-lang-listbox")}`);
  await new Promise((r) => setTimeout(r, 150));
  if (await evalJs(cdp, isOpen("ks-select-lang-listbox"))) throw new Error("Select reopened after trigger toggle");
  console.log("    PASS Select top-layer listbox, Cyrillic typeahead, Enter/pointer commit keep trigger focus, trigger toggles");

  // Escape inside a modal Dialog closes only the listbox; the next Escape closes the dialog.
  await clickElement(cdp, q("ks-cc-dialog-open"), "open core controls dialog");
  await waitStatus("dialog=true ");
  await waitForCondition(cdp, "dialog select mounted", `() => Boolean(${q("ks-dialog-select-trigger")})`);
  await clickElement(cdp, q("ks-dialog-select-trigger"), "open dialog Select");
  await waitForCondition(cdp, "dialog Select open", `() => ${isOpen("ks-dialog-select-listbox")}`);
  await key("Escape");
  await waitForCondition(cdp, "Escape closes dialog listbox", `() => !${isOpen("ks-dialog-select-listbox")}`);
  await new Promise((r) => setTimeout(r, 100));
  if (!(await status()).includes("dialog=true ")) throw new Error(`Escape on listbox closed the dialog: ${await status()}`);
  await waitFocus("ks-dialog-select-trigger");
  await key("Escape");
  await waitStatus("dialog=false ");
  console.log("    PASS Select Escape inside a modal Dialog closes only the listbox");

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
  // A browser close the app has not heard of yet (Chromium fires `[popover]` `toggle` in a later
  // task, as after the press's light dismiss above) must reach the app before a focus change:
  // close natively and refocus in ONE task, before `toggle` fires, deterministically. Hovering
  // the trigger first keeps the app's tooltip open across the `blur` (as after the press, when the
  // pointer still rests on the button), so only the native close can close it.
  const copyBtn = await rect("ks-tooltip-copy-btn");
  await mouseAt("mouseMoved", 1, 1, 0);
  await mouseAt("mouseMoved", copyBtn.x + copyBtn.w / 2, copyBtn.y + copyBtn.h / 2, 0);
  const describedNow = `(${q("ks-tooltip-copy-btn")}?.getAttribute('aria-describedby') || '').split(' ').includes('ks-tooltip-copy-bubble')
    && ${isOpen("ks-tooltip-copy-bubble")}`;
  const sameTask = await evalJs(
    cdp,
    `(() => {
      document.getElementById('ks-tooltip-copy-bubble').hidePopover();
      const b = ${q("ks-tooltip-copy-btn")};
      b.blur();
      b.focus();
      return ${describedNow};
    })()`
  );
  if (!sameTask) throw new Error("Natively closed tooltip must reopen on the refocus in the same task");
  await new Promise((r) => setTimeout(r, 100));
  if (!(await evalJs(cdp, describedNow))) throw new Error("The late native toggle must not close the refocused tooltip");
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
