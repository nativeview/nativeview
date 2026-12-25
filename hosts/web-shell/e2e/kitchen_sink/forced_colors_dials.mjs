/**
 * Pixel-level forced-colors verification for real `Dial` (`ks-dial-*`) and `RotaryDial`
 * (`ks-angular-bounded`) rendered by Kitchen Sink in headless Chrome.
 *
 * Computed styles alone cannot detect low-contrast overlapping strokes or translucent system
 * `Highlight`. This suite decodes real CDP element screenshots (`Page.captureScreenshot`),
 * measures WCAG relative luminance contrast against `Canvas`, and measures the actual rendered
 * radial stroke thickness of both the unfilled rail and the filled arc in forced-light and
 * forced-dark modes.
 */

import fs from "node:fs";
import path from "node:path";
import { decodePngBuffer } from "../golden_png.mjs";

function relLuminance(r, g, b) {
  const lin = (c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrastRatio(a, b) {
  const l1 = relLuminance(a[0], a[1], a[2]);
  const l2 = relLuminance(b[0], b[1], b[2]);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

function pixelAt(img, x, y) {
  const ix = Math.max(0, Math.min(img.width - 1, Math.round(x)));
  const iy = Math.max(0, Math.min(img.height - 1, Math.round(y)));
  const off = (iy * img.width + ix) * 4;
  return [img.rgba[off], img.rgba[off + 1], img.rgba[off + 2]];
}

/**
 * Samples along a radial ray from `center` at `angleDeg` (0° = 3 o'clock, clockwise) across
 * radii `[rMin, rMax]` in steps of 0.5 px and returns peak contrast against `bg` and rendered
 * ink width in CSS pixels (contiguous span of samples with contrast >= 2.0).
 */
function measureRadialStroke(img, scale, center, angleDeg, rMin, rMax, bg) {
  const rad = (angleDeg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  let peakContrast = 1;
  let peakRgb = bg;
  let firstInk = null;
  let lastInk = null;
  for (let r = rMin; r <= rMax; r += 0.5) {
    const rgb = pixelAt(img, (center.x + r * cos) * scale, (center.y + r * sin) * scale);
    const c = contrastRatio(rgb, bg);
    if (c > peakContrast) {
      peakContrast = c;
      peakRgb = rgb;
    }
    if (c >= 2.0) {
      if (firstInk === null) firstInk = r;
      lastInk = r;
    }
  }
  const widthPx = firstInk === null ? 0 : lastInk - firstInk + 0.5;
  return { peakContrast, peakRgb, widthPx };
}

async function captureElementPng(cdp, evalJs, selector, savePath) {
  const box = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      el.scrollIntoView({ block: 'center', inline: 'center' });
      const r = el.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height, dpr: window.devicePixelRatio || 1 };
    })()`
  );
  if (!box || box.width < 10 || box.height < 10) {
    throw new Error(`[ForcedColors/Dials] Element ${selector} missing or degenerate: ${JSON.stringify(box)}`);
  }
  await evalJs(cdp, `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const clip = { x: Math.max(0, box.x), y: Math.max(0, box.y), width: box.width, height: box.height, scale: 1 };
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png", clip });
  const buf = Buffer.from(data, "base64");
  if (savePath) {
    fs.writeFileSync(savePath, buf);
  }
  const img = decodePngBuffer(buf, selector);
  return { img, box, scale: img.width / box.width };
}

async function setForcedColors(cdp, scheme, reducedMotion = true) {
  const features = [
    { name: "forced-colors", value: "active" },
    { name: "prefers-color-scheme", value: scheme },
  ];
  if (reducedMotion) {
    features.push({ name: "prefers-reduced-motion", value: "reduce" });
  }
  await cdp.send("Emulation.setEmulatedMedia", { features });
}

export async function runForcedColorsDialsSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir,
}) {
  // Navigate to Motion where both DialCard (`ks-dial-*`) and AngularDragCard (`ks-angular-bounded`) live.
  await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-motion"]')`, "ks-nav-motion");
  await waitForCondition(
    cdp,
    "DialCard and RotaryDial visible in Motion section",
    () =>
      Boolean(document.querySelector('[data-testid="ks-dial-fill"]')) &&
      Boolean(document.querySelector('[data-testid="ks-angular-bounded-dial"]'))
  );

  // Check both forced-light and forced-dark polarities with real pixel contrast & width checks.
  for (const scheme of ["light", "dark"]) {
    await setForcedColors(cdp, scheme, true);
    await waitForCondition(
      cdp,
      `Dial switches to thin rail under forced-${scheme}`,
      () => {
        const trackPath = document.querySelector('[data-testid="ks-dial-fill"] [data-slot="dial-track"] path');
        const fillPath = document.querySelector('[data-testid="ks-dial-fill"] [data-slot="dial-value"] path');
        const tw = parseFloat(trackPath?.getAttribute("stroke-width") || "0");
        const fw = parseFloat(fillPath?.getAttribute("stroke-width") || "0");
        return tw > 0 && fw > 0 && tw < fw * 0.4;
      }
    );

    // 1. `ks-dial-fill` (100px Open dial, value=72%): 9 o'clock (180°) is filled, 3:30 (15°) is rail.
    const dialShotPath = qaDir ? path.join(qaDir, `forced-colors-dials-${scheme}.png`) : null;
    if (dialShotPath) {
      await captureElementPng(cdp, evalJs, '[data-testid="ks-dial-card"]', dialShotPath);
    }
    const dialShot = await captureElementPng(cdp, evalJs, '[data-testid="ks-dial-fill"]', null);
    const dialBg = pixelAt(dialShot.img, 2 * dialShot.scale, 2 * dialShot.scale);
    const dialCenter = { x: dialShot.box.width * 0.5, y: dialShot.box.height * 0.5 };
    const dialFill = measureRadialStroke(dialShot.img, dialShot.scale, dialCenter, 180, 35, 49.5, dialBg);
    const dialRail = measureRadialStroke(dialShot.img, dialShot.scale, dialCenter, 15, 35, 49.5, dialBg);
    if (dialFill.peakContrast < 3.0 || dialRail.peakContrast < 3.0) {
      throw new Error(
        `[ForcedColors/Dials] ks-dial-fill contrast < 3:1 in forced-${scheme}: bg=${JSON.stringify(dialBg)} fill=${JSON.stringify(dialFill)} rail=${JSON.stringify(dialRail)}`
      );
    }
    if (dialFill.widthPx < dialRail.widthPx * 2.0 || dialRail.widthPx < 1.0) {
      throw new Error(
        `[ForcedColors/Dials] ks-dial-fill rendered widths not distinct in forced-${scheme}: fill=${dialFill.widthPx}px rail=${dialRail.widthPx}px`
      );
    }

    // 2. `ks-angular-bounded-dial` (184px RotaryDial): set to 50% via keyboard, verify rail vs fill pixels.
    await evalJs(cdp, `document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.focus()`);
    await pressKey(cdp, { key: "Home", code: "Home", windowsVirtualKeyCode: 36 });
    await waitForCondition(
      cdp,
      `RotaryDial at 0% (Home) in forced-${scheme}`,
      () => Number(document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.getAttribute("aria-valuenow")) === 0
    );
    // PageUp = 4 steps * 5 = 20 -> 2x PageUp + 2x ArrowRight = 50%.
    for (const k of [
      { key: "PageUp", code: "PageUp", windowsVirtualKeyCode: 33 },
      { key: "PageUp", code: "PageUp", windowsVirtualKeyCode: 33 },
      { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 },
      { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 },
    ]) {
      await pressKey(cdp, k);
    }
    await waitForCondition(
      cdp,
      `RotaryDial at 50% in forced-${scheme}`,
      () => Number(document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.getAttribute("aria-valuenow")) === 50
    );

    const rotShotPath = qaDir ? path.join(qaDir, `forced-colors-rotary-${scheme}.png`) : null;
    const rotShot = await captureElementPng(cdp, evalJs, '[data-testid="ks-angular-bounded-dial"]', rotShotPath);
    const rotBg = pixelAt(rotShot.img, 2 * rotShot.scale, 2 * rotShot.scale);
    const rotCenter = { x: rotShot.box.width * 0.5, y: rotShot.box.height * 0.5 };
    // track_r = 184/2 - max(11*1.15, 11) - 3 = 76.35; radial band [70, 84] stays clear of ticks (<= 67).
    const rotFill = measureRadialStroke(rotShot.img, rotShot.scale, rotCenter, 180, 70, 84, rotBg);
    const rotRail = measureRadialStroke(rotShot.img, rotShot.scale, rotCenter, 0, 70, 84, rotBg);
    if (rotFill.peakContrast < 3.0 || rotRail.peakContrast < 3.0) {
      throw new Error(
        `[ForcedColors/Dials] RotaryDial contrast < 3:1 in forced-${scheme}: bg=${JSON.stringify(rotBg)} fill=${JSON.stringify(rotFill)} rail=${JSON.stringify(rotRail)}`
      );
    }
    if (rotFill.widthPx < rotRail.widthPx * 2.0 || rotRail.widthPx < 1.0) {
      throw new Error(
        `[ForcedColors/Dials] RotaryDial rendered widths not distinct in forced-${scheme}: fill=${rotFill.widthPx}px rail=${rotRail.widthPx}px`
      );
    }

    // Check 100% (End): 3 o'clock becomes thick fill too.
    await pressKey(cdp, { key: "End", code: "End", windowsVirtualKeyCode: 35 });
    await waitForCondition(
      cdp,
      `RotaryDial at 100% (End) in forced-${scheme}`,
      () => Number(document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.getAttribute("aria-valuenow")) === 100
    );
    const rot100 = await captureElementPng(cdp, evalJs, '[data-testid="ks-angular-bounded-dial"]', null);
    const rot100Right = measureRadialStroke(rot100.img, rot100.scale, rotCenter, 0, 70, 84, rotBg);
    if (rot100Right.widthPx < rotRail.widthPx * 2.0) {
      throw new Error(
        `[ForcedColors/Dials] RotaryDial 100% did not thicken 3 o'clock arc in forced-${scheme}: ${rot100Right.widthPx}px vs rail ${rotRail.widthPx}px`
      );
    }

    console.log(
      `    PASS Dials forced-${scheme} pixels (Dial fill ${dialFill.widthPx.toFixed(1)}px/${dialFill.peakContrast.toFixed(1)}:1 vs rail ${dialRail.widthPx.toFixed(1)}px/${dialRail.peakContrast.toFixed(1)}:1; Rotary fill ${rotFill.widthPx.toFixed(1)}px/${rotFill.peakContrast.toFixed(1)}:1 vs rail ${rotRail.widthPx.toFixed(1)}px/${rotRail.peakContrast.toFixed(1)}:1)`
    );
  }

  // 3. Value transition on Dial (`ks-dial-next`: 72% -> 18%) swaps 12 o'clock from thick fill to thin rail.
  await setForcedColors(cdp, "light", true);
  await clickElement(cdp, `document.querySelector('[data-testid="ks-dial-next"]')`, "ks-dial-next");
  await waitForCondition(
    cdp,
    "ks-dial-fill updated to 18%",
    () => Number(document.querySelector('[data-testid="ks-dial-fill"]')?.getAttribute("aria-valuenow")) === 18
  );
  const dial18 = await captureElementPng(cdp, evalJs, '[data-testid="ks-dial-fill"]', null);
  const bg18 = pixelAt(dial18.img, 2 * dial18.scale, 2 * dial18.scale);
  const c18 = { x: dial18.box.width * 0.5, y: dial18.box.height * 0.5 };
  const topRail18 = measureRadialStroke(dial18.img, dial18.scale, c18, 270, 35, 49.5, bg18);
  const lowFill18 = measureRadialStroke(dial18.img, dial18.scale, c18, 158, 35, 49.5, bg18);
  if (lowFill18.widthPx < topRail18.widthPx * 2.0) {
    throw new Error(
      `[ForcedColors/Dials] ks-dial-fill at 18% failed shape check: 8:15 fill=${lowFill18.widthPx}px vs 12:00 rail=${topRail18.widthPx}px`
    );
  }

  // 4. Mid-drag on RotaryDial: drag from the 100% thumb (45°) counterclockwise to 9 o'clock (180°).
  const dragBox = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-angular-bounded-dial"]');
      el.scrollIntoView({ block: 'center' });
      const r = el.getBoundingClientRect();
      return { cx: r.left + r.width / 2, cy: r.top + r.height / 2, r: 76 };
    })()`
  );
  const startRad = (45 * Math.PI) / 180;
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: dragBox.cx + dragBox.r * Math.cos(startRad),
    y: dragBox.cy + dragBox.r * Math.sin(startRad),
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  for (const deg of [20, 0, 330, 300, 270, 225, 180]) {
    const rad = (deg * Math.PI) / 180;
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: dragBox.cx + dragBox.r * Math.cos(rad),
      y: dragBox.cy + dragBox.r * Math.sin(rad),
      button: "left",
      buttons: 1,
    });
  }
  const midDrag = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-angular-bounded-dial"]');
      const railW = parseFloat(el?.querySelector('[data-slot="rotary-dial-track"] path')?.getAttribute('stroke-width') || '0');
      const fillW = parseFloat(el?.querySelector('[data-slot="rotary-dial-fill"] path')?.getAttribute('stroke-width') || '0');
      return { val: Number(el?.getAttribute('aria-valuenow')), railW, fillW };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: dragBox.cx - dragBox.r,
    y: dragBox.cy,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  if (!(midDrag.val < 95 && midDrag.railW > 0 && midDrag.railW < 4.0)) {
    throw new Error(`[ForcedColors/Dials] RotaryDial mid-drag check failed: ${JSON.stringify(midDrag)}`);
  }

  // 5. Live toggle: turning forced-colors OFF restores normal full-width track; ON narrows it back.
  await cdp.send("Emulation.setEmulatedMedia", { features: [] });
  await waitForCondition(
    cdp,
    "ks-dial-fill restores normal full-width track when forced-colors is cleared",
    () => {
      const tw = parseFloat(
        document.querySelector('[data-testid="ks-dial-fill"] [data-slot="dial-track"] path')?.getAttribute("stroke-width") || "0"
      );
      return tw >= 9.5;
    }
  );
  await setForcedColors(cdp, "light", true);
  await waitForCondition(
    cdp,
    "ks-dial-fill returns to thin rail when forced-colors is re-enabled",
    () => {
      const tw = parseFloat(
        document.querySelector('[data-testid="ks-dial-fill"] [data-slot="dial-track"] path')?.getAttribute("stroke-width") || "0"
      );
      return tw > 0 && tw <= 3.5;
    }
  );
}
