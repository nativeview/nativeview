import { capturePng, findByTestId } from "./helpers.mjs";

/**
 * Section 1 & 1b: Overview `:hover` / `:active` / `:focus-visible` / CursorKind,
 * unmount focus recovery, and declarative shortcuts + modal barrier.
 */
export async function runOverviewSection({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir,
}) {
  await capturePng(cdp, qaDir, "desktop-01-overview");

  // [INV:drag-drop-zero-idle-listeners]: Overview mounts zero drag sources or drop targets.
  const idleDragListeners = await evalJs(cdp, `window.__nvController?.has_any_drag_listeners()`);
  if (idleDragListeners !== false) {
    throw new Error(`Expected zero idle drag listeners on Overview, got ${JSON.stringify(idleDragListeners)}`);
  }

  const restBtn = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-btn-primary"]');
      const dis = document.querySelector('[data-testid="ks-btn-disabled"]');
      el.scrollIntoView({ block: 'center' });
      const cs = getComputedStyle(el);
      const dcs = getComputedStyle(dis);
      const r = el.getBoundingClientRect();
      return { bg: cs.backgroundColor, border: cs.borderColor, cursor: cs.cursor, disCursor: dcs.cursor, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
    })()`
  );
  if (restBtn.cursor !== "pointer") {
    throw new Error(`Expected ks-btn-primary cursor=pointer, got ${restBtn.cursor}`);
  }
  if (restBtn.disCursor !== "not-allowed") {
    throw new Error(`Expected ks-btn-disabled cursor=not-allowed, got ${restBtn.disCursor}`);
  }

  // Hover Primary button -> backgroundColor MUST change.
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: restBtn.cx, y: restBtn.cy, button: "none" });
  // The color changes with a transition; on a busy machine its first frame takes a while.
  let hoverBg = restBtn.bg;
  for (let i = 0; i < 40 && hoverBg === restBtn.bg; i++) {
    await new Promise((r) => setTimeout(r, 80));
    hoverBg = await evalJs(cdp, `getComputedStyle(document.querySelector('[data-testid="ks-btn-primary"]')).backgroundColor`);
  }
  if (hoverBg === restBtn.bg) {
    throw new Error(`Expected :hover to change ks-btn-primary backgroundColor (${restBtn.bg} === ${hoverBg})`);
  }

  // Press Primary button -> :active backgroundColor must differ from both rest AND :hover;
  // mouse click must NOT leave :focus-visible.
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: restBtn.cx, y: restBtn.cy, button: "left", clickCount: 1 });
  await new Promise((r) => setTimeout(r, 60));
  const activeBg = await evalJs(cdp, `getComputedStyle(document.querySelector('[data-testid="ks-btn-primary"]')).backgroundColor`);
  if (activeBg === restBtn.bg || activeBg === hoverBg) {
    throw new Error(`Expected :active to differ from both rest (${restBtn.bg}) and :hover (${hoverBg}), got ${activeBg}`);
  }
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: restBtn.cx, y: restBtn.cy, button: "left", clickCount: 1 });
  await new Promise((r) => setTimeout(r, 60));
  const pointerFocusVisible = await evalJs(cdp, `document.querySelector('[data-testid="ks-btn-primary"]').matches(':focus-visible')`);
  if (pointerFocusVisible) {
    throw new Error("Mouse click on button must NOT trigger :focus-visible");
  }

  // Keyboard Tab -> the next button matches :focus-visible and shows one ring: its own, in place of
  // the outline of the browser.
  await pressKey(cdp, { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  await new Promise((r) => setTimeout(r, 80));
  const tabFocusInfo = await evalJs(
    cdp,
    `(() => {
      const ae = document.activeElement;
      if (!ae) return null;
      const cs = getComputedStyle(ae);
      return {
        tag: ae.tagName,
        focusVisible: ae.matches(':focus-visible'),
        outlineStyle: cs.outlineStyle,
        boxShadow: cs.boxShadow,
      };
    })()`
  );
  if (
    !tabFocusInfo ||
    !tabFocusInfo.focusVisible ||
    tabFocusInfo.outlineStyle !== "none" ||
    !/\b0px 0px 0px [1-9][\d.]*px/.test(tabFocusInfo.boxShadow)
  ) {
    throw new Error(`Expected Tab key to activate :focus-visible with a focus ring and no outline, got ${JSON.stringify(tabFocusInfo)}`);
  }

  // =========================================================================
  // 1b. Tier-1 Focus Recovery, :focus-visible Input Parity & Declarative Shortcuts
  // =========================================================================
  // Mouse click on text input MUST match :focus-visible (W3C text-entry rule).
  await clickElement(cdp, findByTestId("ks-shortcut-input"), "Focus shortcut test input via mouse");
  const inputFocusVisible = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-shortcut-input"]');
      return Boolean(inp && document.activeElement === inp && inp.matches(':focus-visible'));
    })()`
  );
  if (!inputFocusVisible) {
    throw new Error("Mouse click on text input must activate :focus-visible");
  }

  // Unmount focus recovery: focus Row 0 button via pointer then Tab to Row 1 so Row 1 has real
  // keyboard :focus-visible, then press Enter to remove Row 1 -> focus MUST land on Row 2 with
  // :focus-visible preserved; pressing Enter again removes last row -> recovers backward to Row 0!
  await clickElement(cdp, findByTestId("ks-recovery-remove-0"), "Focus Row 0 remove button");
  // Clicking Remove-0 removes Row 0, so reset first and Tab from Reset or focus Row 0 without activating.
  await clickElement(cdp, findByTestId("ks-recovery-reset"), "Reset recovery rows");
  await waitForCondition(
    cdp,
    "All 3 recovery rows restored",
    () =>
      Boolean(document.querySelector('[data-testid="ks-recovery-remove-0"]')) &&
      Boolean(document.querySelector('[data-testid="ks-recovery-remove-1"]')) &&
      Boolean(document.querySelector('[data-testid="ks-recovery-remove-2"]'))
  );
  // Move focus cleanly to Row 0 via JS focus(), then Tab once to Row 1 so Chromium grants real
  // keyboard :focus-visible to Row 1!
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-recovery-remove-0"]');
      el.scrollIntoView({ block: 'center' });
      el.focus();
    })()`
  );
  await pressKey(cdp, { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  await waitForCondition(
    cdp,
    "Tab moved keyboard :focus-visible to ks-recovery-remove-1",
    () => {
      const ae = document.activeElement;
      return ae?.dataset?.testid === "ks-recovery-remove-1" && ae.matches(":focus-visible");
    }
  );
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await waitForCondition(
    cdp,
    "Removing focused Row 1 recovered focus to Row 2 with :focus-visible preserved",
    () => {
      const gone = !document.querySelector('[data-testid="ks-recovery-row-1"]');
      const ae = document.activeElement;
      return gone && ae !== document.body && ae?.dataset?.testid === "ks-recovery-remove-2" && ae.matches(":focus-visible");
    }
  );
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await waitForCondition(
    cdp,
    "Removing last focused Row 2 recovered focus backward to Row 0 with :focus-visible preserved",
    () => {
      const gone = !document.querySelector('[data-testid="ks-recovery-row-2"]');
      const ae = document.activeElement;
      return gone && ae !== document.body && ae?.dataset?.testid === "ks-recovery-remove-0" && ae.matches(":focus-visible");
    }
  );
  await clickElement(cdp, findByTestId("ks-recovery-reset"), "Restore recovery rows after unmount test");

  // Declarative Shortcuts: physical Cyrillic Cmd/Ctrl+K, bare `/` suppressed inside <input>,
  // open keep_mounted modal blocks background shortcuts, Escape closes & restores focus.
  const primaryMod = await evalJs(cdp, `/Mac|iPhone|iPad|iPod/i.test(navigator.platform) ? 4 : 2`);
  await waitForCondition(
    cdp,
    "Initial shortcut status is cmdk=0 slash=0",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=0 slash=0"
  );
  await pressKey(cdp, { key: "л", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: primaryMod });
  await waitForCondition(
    cdp,
    "Cyrillic physical Primary+KeyK fired declarative shortcut",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=1 slash=0"
  );
  await pressKey(cdp, { key: "/", code: "Slash", windowsVirtualKeyCode: 191, text: "/" });
  await waitForCondition(
    cdp,
    "Bare / outside text input fired shortcut",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=1 slash=1"
  );
  await clickElement(cdp, findByTestId("ks-shortcut-input"), "Focus shortcut input for / suppression");
  await pressKey(cdp, { key: "/", code: "Slash", windowsVirtualKeyCode: 191, text: "/" });
  await new Promise((r) => setTimeout(r, 80));
  const inputSuppressed = await evalJs(
    cdp,
    `(() => ({
      status: (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim(),
      val: document.querySelector('[data-testid="ks-shortcut-input"]')?.value || '',
    }))()`
  );
  if (inputSuppressed.status !== "cmdk=1 slash=1" || !inputSuppressed.val.includes("/")) {
    throw new Error(`Expected / inside <input> to suppress shortcut and type '/': ${JSON.stringify(inputSuppressed)}`);
  }

  // Open keep_mounted modal -> background Primary+KeyK blocked -> Escape closes & restores focus
  // -> closed keep_mounted modal no longer blocks Primary+KeyK!
  await clickElement(cdp, findByTestId("ks-shortcut-modal-open"), "Open scoped shortcut modal");
  await waitForCondition(
    cdp,
    "Scoped shortcut modal opened",
    () => Boolean(document.querySelector('[data-testid="ks-shortcut-modal"]')?.open)
  );
  await pressKey(cdp, { key: "л", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: primaryMod });
  await new Promise((r) => setTimeout(r, 80));
  const blockedStatus = await evalJs(
    cdp,
    `(document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim()`
  );
  if (blockedStatus !== "cmdk=1 slash=1") {
    throw new Error(`Open modal shortcut barrier must block background Primary+KeyK, got ${blockedStatus}`);
  }
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Escape closed scoped modal and restored focus away from document.body",
    () => {
      const dlg = document.querySelector('[data-testid="ks-shortcut-modal"]');
      return Boolean(dlg && !dlg.open && document.activeElement !== document.body);
    }
  );
  await pressKey(cdp, { key: "л", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: primaryMod });
  await waitForCondition(
    cdp,
    "Closed keep_mounted modal no longer blocks background Primary+KeyK",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=2 slash=1"
  );

  // A browser close the app has not heard of yet (Chromium fires `<dialog>` `close` only at the
  // next animation frame) must not block the next shortcut: close natively and press Primary+K
  // in ONE task, before that frame, deterministically.
  await clickElement(cdp, findByTestId("ks-shortcut-modal-open"), "Reopen scoped shortcut modal");
  await waitForCondition(
    cdp,
    "Scoped shortcut modal reopened",
    () => Boolean(document.querySelector('[data-testid="ks-shortcut-modal"]')?.open)
  );
  const sameTaskStatus = await evalJs(
    cdp,
    `(() => {
      const dlg = document.querySelector('[data-testid="ks-shortcut-modal"]');
      dlg.close();
      const apple = ${primaryMod === 4};
      (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', {
        key: 'k', code: 'KeyK', keyCode: 75, metaKey: apple, ctrlKey: !apple,
        bubbles: true, cancelable: true,
      }));
      return (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim();
    })()`
  );
  if (sameTaskStatus !== "cmdk=3 slash=1") {
    throw new Error(`Natively closed modal must release Primary+KeyK before its close event, got ${sameTaskStatus}`);
  }
  await new Promise((r) => setTimeout(r, 100));
  const afterCloseEvent = await evalJs(
    cdp,
    `(document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim()`
  );
  if (afterCloseEvent !== "cmdk=3 slash=1") {
    throw new Error(`The late native close event must not change shortcut state, got ${afterCloseEvent}`);
  }
}
