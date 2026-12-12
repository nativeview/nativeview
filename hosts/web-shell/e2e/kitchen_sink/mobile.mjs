import { runVectorSectionSuite } from "../graphics/vector_section.mjs";
import { capturePng, findByTestId, setViewport } from "./helpers.mjs";

/**
 * Section 6: Motion & Vector navigation, post-Layout drag listener detachment,
 * and responsive Mobile (390x844) behavioral + zero-overflow QA.
 */
export async function runMotionAndMobileSection({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir,
}) {
  await clickElement(cdp, findByTestId("ks-nav-motion"), "Navigate to Motion section");
  await waitForCondition(cdp, "Motion section mounted", () => Boolean(document.querySelector('[data-testid="section-motion"]')));
  await capturePng(cdp, qaDir, "desktop-06-motion");

  // 6b. Vector Graphics (`nv.svg` inline <svg>), then back to Motion for the checks below.
  await runVectorSectionSuite({ cdp, evalJs, waitForCondition, clickElement, qaDir });
  await clickElement(cdp, findByTestId("ks-nav-motion"), "Back to Motion section");
  await waitForCondition(cdp, "Motion section remounted", () => Boolean(document.querySelector('[data-testid="section-motion"]')));

  // [INV:drag-drop-zero-idle-listeners]: Leaving Layout detaches every drag listener cleanly.
  const postLayoutDragListeners = await evalJs(cdp, `window.__nvController?.has_any_drag_listeners()`);
  if (postLayoutDragListeners !== false) {
    throw new Error(`Expected drag listeners to detach after leaving Layout, got ${JSON.stringify(postLayoutDragListeners)}`);
  }

  // Responsive Mobile (390x844) behavioral + zero-overflow + SplitPane + Dialog/BottomSheet
  // checks run UNCONDITIONALLY (only `capturePng` is gated on `qaDir`).
  await setViewport(cdp, 390, 844, true);
  for (const [navTid, secTid, shot] of [
    ["ks-mobile-tab-overview", "section-overview", "mobile-01-overview"],
    ["ks-mobile-tab-forms", "section-forms", "mobile-02-forms"],
    ["ks-mobile-tab-selection", "section-selection", "mobile-03-selection"],
    ["ks-mobile-tab-overlays", "section-overlays", "mobile-04-overlays"],
    ["ks-mobile-tab-layout", "section-layout", "mobile-05-layout"],
    ["ks-mobile-tab-motion", "section-motion", "mobile-06-motion"],
    ["ks-mobile-tab-vector", "section-vector", "mobile-07-vector"],
  ]) {
    await clickElement(cdp, findByTestId(navTid), `Mobile nav ${navTid}`);
    await waitForCondition(cdp, `Mobile ${secTid} mounted`, `() => Boolean(document.querySelector('[data-testid="${secTid}"]'))`);
    await capturePng(cdp, qaDir, shot);
    const ov = await evalJs(cdp, `({ sw: document.documentElement.scrollWidth, iw: window.innerWidth })`);
    if (ov.sw > ov.iw + 2) {
      throw new Error(`Mobile horizontal overflow in ${shot}: scrollWidth=${ov.sw} > innerWidth=${ov.iw}`);
    }
    if (secTid === "section-layout") {
      const mobileSp = await evalJs(
        cdp,
        `(() => {
          const root = document.querySelector('[data-testid="ks-split-pane"]');
          const pri = document.querySelector('[data-testid="ks-split-pane-primary"]');
          const sec = document.querySelector('[data-testid="ks-split-pane-secondary"]');
          const cqSize = document.querySelector('[data-testid="ks-cq-size"]');
          if (!root || !pri || !sec) return null;
          const rr = root.getBoundingClientRect();
          const pr = pri.getBoundingClientRect();
          const sr = sec.getBoundingClientRect();
          const cqr = cqSize ? cqSize.getBoundingClientRect() : null;
          return {
            rootRight: rr.right,
            priWidth: pr.width,
            priRight: pr.right,
            secWidth: sr.width,
            secRight: sr.right,
            cqSizeRight: cqr ? cqr.right : 0,
            iw: window.innerWidth,
            rootOverflow: root.scrollWidth > root.clientWidth + 2,
          };
        })()`
      );
      if (
        !mobileSp ||
        mobileSp.priWidth < 60 ||
        mobileSp.secWidth < 60 ||
        mobileSp.secRight > mobileSp.iw + 2 ||
        mobileSp.cqSizeRight > mobileSp.priRight + 1 ||
        mobileSp.rootOverflow
      ) {
        throw new Error(`Mobile SplitPane clipping/overflow detected: ${JSON.stringify(mobileSp)}`);
      }
    }
    if (secTid === "section-forms") {
      // Mobile (390x844) Forms interaction:
      // 1. Assert freshly-mounted initial state BEFORE clicking reset (Clean + Needs Fix, zero premature errors).
      const initialForm = await evalJs(
        cdp,
        `(() => {
          const card = document.querySelector('[data-testid="ks-form-card"]')?.textContent || "";
          return {
            clean: card.includes("Clean"),
            needsFix: card.includes("Needs Fix"),
            emailErr: Boolean(document.getElementById("ks-input-email-error")),
            status: Boolean(document.querySelector('[data-testid="ks-form-status"]')),
          };
        })()`
      );
      if (!initialForm.clean || !initialForm.needsFix || initialForm.emailErr || initialForm.status) {
        throw new Error(`Initial mobile Forms state wrong before reset: ${JSON.stringify(initialForm)}`);
      }
      // 2. Blur on empty email triggers `on_blur` touch -> reveals email error without submit banner.
      await clickElement(cdp, findByTestId("ks-input-email"), "Mobile focus email for on_blur");
      await evalJs(cdp, `document.querySelector('[data-testid="ks-input-email"]')?.blur()`);
      await waitForCondition(
        cdp,
        "Mobile email on_blur revealed error",
        () => Boolean(document.getElementById("ks-input-email-error"))
      );
      // 3. Pressing Enter inside email triggers `on_submit` -> surfaces role=status banner.
      await clickElement(cdp, findByTestId("ks-input-email"), "Mobile focus email for Enter on_submit");
      await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
      await waitForCondition(
        cdp,
        "Mobile form Enter on_submit revealed role=status banner",
        () => {
          const st = document.querySelector('[data-testid="ks-form-status"]');
          return Boolean(
            document.getElementById("ks-input-email-error") &&
              st &&
              st.getAttribute("role") === "status" &&
              (st.textContent || "").includes("first: email")
          );
        }
      );
      await clickElement(cdp, findByTestId("ks-form-fill-valid"), "Mobile Fill Sample");
      await waitForCondition(
        cdp,
        "Mobile form shows Valid after Fill Sample",
        () => (document.querySelector('[data-testid="ks-form-card"]')?.textContent || "").includes("Valid")
      );
      await clickElement(cdp, findByTestId("ks-form-submit"), "Mobile submit valid form");
      await waitForCondition(
        cdp,
        "Mobile form submitted cleanly",
        () =>
          (document.querySelector('[data-testid="ks-form-status"]')?.textContent || "").includes(
            "Form validated and submitted cleanly!"
          )
      );
      await clickElement(cdp, findByTestId("ks-form-reset"), "Mobile reset form after submit");
      await waitForCondition(
        cdp,
        "Mobile form returned to Clean + Needs Fix after reset",
        () => {
          const card = document.querySelector('[data-testid="ks-form-card"]')?.textContent || "";
          return card.includes("Clean") && card.includes("Needs Fix") && !document.querySelector('[data-testid="ks-form-status"]');
        }
      );
      // Open Workbench popover on mobile to verify inspector a11y label and theme cycling.
      await clickElement(cdp, findByTestId("ks-workbench-toggle"), "Open mobile Workbench popover");
      await waitForCondition(
        cdp,
        "Mobile Workbench popover mounted",
        () => Boolean(document.querySelector('[data-testid="ks-workbench-panel"]'))
      );
      const mobileAutofill = await evalJs(
        cdp,
        `(() => {
          const ids = ["ks-input-cc-number", "ks-input-cc-exp", "ks-input-cc-csc"];
          const rects = ids.map((id) => {
            const el = document.querySelector('[data-testid="' + id + '"]');
            const r = el?.getBoundingClientRect();
            return r ? { id, left: r.left, right: r.right, width: r.width } : null;
          });
          return {
            rects,
            searchLabel: document.querySelector('[data-testid="ks-search-input"]')?.getAttribute('aria-label') || '',
            inspectorLabel: document.querySelector('[data-testid="ks-inspector-toggle"]')?.getAttribute('aria-label') || '',
          };
        })()`
      );
      if (
        mobileAutofill.rects.some((r) => !r || r.left < -1 || r.right > 391 || r.width < 80) ||
        mobileAutofill.searchLabel !== "Filter gallery components" ||
        mobileAutofill.inspectorLabel !== "Toggle visual layout inspector"
      ) {
        throw new Error(`Mobile autofill/a11y check failed: ${JSON.stringify(mobileAutofill)}`);
      }
      // Appearance polarity switch on mobile: Light vs Dark explicitly compared (independent of host OS default).
      await clickElement(cdp, findByTestId("ks-theme-toggle"), "Mobile theme Auto -> Light");
      await waitForCondition(
        cdp,
        "Mobile theme switched to Light",
        () => (document.querySelector('[data-testid="ks-theme-toggle"]')?.textContent || "").includes("Theme: Light")
      );
      const bgLight = await evalJs(
        cdp,
        `getComputedStyle(document.querySelector('[data-testid="kitchen-sink-root"]')).backgroundColor`
      );
      await clickElement(cdp, findByTestId("ks-theme-toggle"), "Mobile theme Light -> Dark");
      await waitForCondition(
        cdp,
        "Mobile theme switched to Dark",
        () => (document.querySelector('[data-testid="ks-theme-toggle"]')?.textContent || "").includes("Theme: Dark")
      );
      const bgDark = await evalJs(
        cdp,
        `getComputedStyle(document.querySelector('[data-testid="kitchen-sink-root"]')).backgroundColor`
      );
      await clickElement(cdp, findByTestId("ks-theme-toggle"), "Mobile theme Dark -> Auto");
      await waitForCondition(
        cdp,
        "Mobile theme restored to Auto",
        () => (document.querySelector('[data-testid="ks-theme-toggle"]')?.textContent || "").includes("Theme: Auto")
      );
      await clickElement(cdp, findByTestId("ks-workbench-toggle"), "Close mobile Workbench popover");
      if (bgLight === bgDark) {
        throw new Error(`Expected Theme: Light background (${bgLight}) to differ from Theme: Dark (${bgDark})`);
      }
    }
  }
  // Verify mobile open Dialog & BottomSheet cleanly!
  await clickElement(cdp, findByTestId("ks-mobile-tab-overlays"), "Mobile nav Overlays for Dialog/Sheet");
  await waitForCondition(cdp, "Mobile overlays mounted", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Mobile open Dialog");
  await waitForCondition(cdp, "Mobile Dialog open", () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal")));
  const mobileDlgRect = await evalJs(
    cdp,
    `(() => { const r = document.querySelector('[data-testid="ks-dialog"]')?.getBoundingClientRect(); return r ? { left: r.left, right: r.right, top: r.top, bottom: r.bottom } : null; })()`
  );
  if (!mobileDlgRect || mobileDlgRect.left < -1 || mobileDlgRect.right > 391 || mobileDlgRect.top < -1 || mobileDlgRect.bottom > 845) {
    throw new Error(`Mobile Dialog exceeds 390x844 viewport: ${JSON.stringify(mobileDlgRect)}`);
  }
  await capturePng(cdp, qaDir, "mobile-04b-dialog-open");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(cdp, "Mobile Dialog closed", () => !document.querySelector('[data-testid="ks-dialog"]'));

  await clickElement(cdp, findByTestId("ks-sheet-half"), "Mobile open BottomSheet");
  await waitForCondition(cdp, "Mobile BottomSheet open", () => Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]')?.matches(":modal")));
  const mobileSheetRect = await evalJs(
    cdp,
    `(() => { const r = document.querySelector('[data-testid="ks-bottom-sheet"]')?.getBoundingClientRect(); return r ? { left: r.left, right: r.right, top: r.top, bottom: r.bottom } : null; })()`
  );
  if (!mobileSheetRect || mobileSheetRect.left < -1 || mobileSheetRect.right > 391 || mobileSheetRect.bottom > 845) {
    throw new Error(`Mobile BottomSheet exceeds 390x844 viewport: ${JSON.stringify(mobileSheetRect)}`);
  }
  await capturePng(cdp, qaDir, "mobile-04c-bottomsheet-open");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(cdp, "Mobile BottomSheet closed", () => !document.querySelector('[data-testid="ks-bottom-sheet"]'));

  await setViewport(cdp, 1280, 840, false);
}
