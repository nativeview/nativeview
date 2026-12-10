import { capturePng, findByTestId } from "./helpers.mjs";

async function scrollGesture(cdp, x, y, { xDistance = 0, yDistance = 0 }) {
  const rx = Math.round(x);
  const ry = Math.round(y);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: rx, y: ry, button: "none" });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: rx,
    y: ry,
    xDistance,
    yDistance,
    speed: 1200,
    gestureSourceType: "mouse",
  });
}

/**
 * Live Chrome CDP verification of all 6 `nativeview-virtual-list` showcase modes in Kitchen Sink:
 * Auto-Measured Feed, Horizontal Carousel, Masonry Waterfall, SliverScrollView + StickyMode::Push,
 * Un-inverted Streaming Chat, and Recycled 100k List — plus zero `ResizeObserver loop` warnings.
 */
export async function runVirtualizationModesSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  qaDir,
}) {
  await evalJs(
    cdp,
    `(() => {
      if (window.__nvRoLoopSpyInstalled) { window.__nvRoLoopWarnings = []; return; }
      window.__nvRoLoopSpyInstalled = true;
      window.__nvRoLoopWarnings = [];
      window.addEventListener('error', (ev) => {
        const msg = String(ev?.message || '');
        if (msg.includes('ResizeObserver')) window.__nvRoLoopWarnings.push('[window.error] ' + msg);
      });
      const origWarn = console.warn.bind(console);
      console.warn = (...args) => {
        const msg = args.map((a) => String(a)).join(' ');
        if (msg.includes('ResizeObserver')) window.__nvRoLoopWarnings.push('[console.warn] ' + msg);
        origWarn(...args);
      };
    })()`
  );

  const scrollCardIntoView = async () => {
    await evalJs(cdp, `document.querySelector('[data-testid="ks-vlist-demos-card"]')?.scrollIntoView({ block: 'center' })`);
    await new Promise((r) => setTimeout(r, 60));
  };

  const clickButtonByText = async (panelTestId, label) => {
    await clickElement(
      cdp,
      `Array.from(document.querySelectorAll('[data-testid="${panelTestId}"] button')).find((b) => (b.textContent || '').trim() === ${JSON.stringify(label)})`,
      `${panelTestId} button "${label}"`
    );
  };

  // 1. Auto-Measured Dynamic Feed
  await clickElement(cdp, findByTestId("ks-vl-demo-auto"), "Switch to Auto-Measured Feed demo");
  await waitForCondition(
    cdp,
    "Auto-Measured Feed mounted with ResizeObserver active",
    () => {
      const items = Array.from(document.querySelectorAll('[data-testid^="ks-vl-auto-list-item-"]'));
      return (
        window.__nvController?.has_layout_observer() === true &&
        items.length >= 4 &&
        items.every((el) => el.getBoundingClientRect().height > 30)
      );
    }
  );
  await scrollCardIntoView();

  const readAuto = () =>
    evalJs(
      cdp,
      `(() => {
        const list = document.querySelector('[data-testid="ks-vl-auto-list"]');
        const items = Array.from(document.querySelectorAll('[data-testid^="ks-vl-auto-list-item-"]'))
          .map((el) => { const r = el.getBoundingClientRect(); return { tid: el.getAttribute('data-testid'), top: r.top, bottom: r.bottom, height: r.height }; })
          .sort((a, b) => a.top - b.top);
        let overlaps = 0;
        for (let i = 1; i < items.length; i++) if (items[i].top < items[i - 1].bottom - 0.5) overlaps++;
        return {
          scrollHeight: list.scrollHeight,
          overlaps,
          item1: items.find((i) => i.tid === 'ks-vl-auto-list-item-1') || null,
          item2: items.find((i) => i.tid === 'ks-vl-auto-list-item-2') || null,
        };
      })()`
    );
  const autoBefore = await readAuto();
  if (autoBefore.overlaps !== 0 || !autoBefore.item1 || !autoBefore.item2) {
    throw new Error(`Auto-Measured Feed initial layout invalid: ${JSON.stringify(autoBefore)}`);
  }

  await clickElement(
    cdp,
    `document.querySelector('[data-testid="ks-vl-auto-list-item-1"] > div') || document.querySelector('[data-testid="ks-vl-auto-list-item-1"]')`,
    "Expand Auto-Measured Feed Card #1"
  );
  await waitForCondition(
    cdp,
    "Auto-Measured Feed Card #1 expanded and reflowed neighbors",
    `() => {
      const el = document.querySelector('[data-testid="ks-vl-auto-list-item-1"]');
      return el && (el.textContent || '').includes('Expanded details') && el.getBoundingClientRect().height > ${autoBefore.item1.height + 8};
    }`
  );
  await new Promise((r) => setTimeout(r, 120));
  const autoAfter = await readAuto();
  const deltaH = autoAfter.item1.height - autoBefore.item1.height;
  const relBefore = autoBefore.item2.top - autoBefore.item1.top;
  const relAfter = autoAfter.item2.top - autoAfter.item1.top;
  if (
    autoAfter.overlaps !== 0 ||
    !(deltaH > 8) ||
    !(relAfter >= relBefore + deltaH - 2.0) ||
    !(autoAfter.scrollHeight >= autoBefore.scrollHeight + deltaH - 4.0)
  ) {
    throw new Error(`Auto-Measured Feed expand reflow invalid: before=${JSON.stringify(autoBefore)} after=${JSON.stringify(autoAfter)}`);
  }
  await capturePng(cdp, qaDir, "desktop-05c-vl-auto");
  console.log(`    PASS Auto-Measured Feed (ResizeObserver expand +${deltaH.toFixed(1)}px, 0 overlaps, scrollHeight ${autoBefore.scrollHeight} -> ${autoAfter.scrollHeight})`);

  // 2. Horizontal Carousel
  await clickElement(cdp, findByTestId("ks-vl-demo-carousel"), "Switch to Horizontal Carousel demo");
  await waitForCondition(
    cdp,
    "Horizontal Carousel mounted with Slide #0",
    () => (document.querySelector('[data-testid="ks-vl-carousel-list"]')?.textContent || "").includes("Slide #0")
  );
  await scrollCardIntoView();

  const carouselInit = await evalJs(
    cdp,
    `(() => {
      const list = document.querySelector('[data-testid="ks-vl-carousel-list"]');
      const items = Array.from(document.querySelectorAll('[data-testid^="ks-vl-carousel-list-item-"]'))
        .map((el) => { const r = el.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, width: r.width }; })
        .sort((a, b) => a.left - b.left);
      let overlaps = 0;
      for (let i = 1; i < items.length; i++) if (items[i].left < items[i - 1].right - 0.5) overlaps++;
      return {
        scrollWidth: list.scrollWidth,
        overlaps,
        sameRow: items.length >= 2 && Math.abs(items[0].top - items[1].top) < 2,
        firstWidth: items[0]?.width || 0,
      };
    })()`
  );
  if (carouselInit.overlaps !== 0 || !carouselInit.sameRow || !(carouselInit.scrollWidth > 15000) || Math.abs(carouselInit.firstWidth - 168) > 2) {
    throw new Error(`Horizontal Carousel initial layout invalid: ${JSON.stringify(carouselInit)}`);
  }

  await clickButtonByText("ks-vl-panel-carousel", "Card #60");
  await waitForCondition(
    cdp,
    "Horizontal Carousel jumped to Slide #60",
    () => {
      const list = document.querySelector('[data-testid="ks-vl-carousel-list"]');
      return list && list.scrollLeft > 8000 && (list.textContent || "").includes("Slide #60");
    }
  );
  const carouselAt60 = await evalJs(
    cdp,
    `(() => { const el = document.querySelector('[data-testid="ks-vl-carousel-list"]'); const r = el.getBoundingClientRect(); return { scrollLeft: el.scrollLeft, cx: r.left + r.width / 2, cy: r.top + r.height / 2 }; })()`
  );
  await capturePng(cdp, qaDir, "desktop-05d-vl-carousel");

  await scrollGesture(cdp, carouselAt60.cx, carouselAt60.cy, { xDistance: -260 });
  await waitForCondition(
    cdp,
    "Horizontal Carousel scrolled horizontally under wheel/trackpad gesture",
    `() => (document.querySelector('[data-testid="ks-vl-carousel-list"]')?.scrollLeft || 0) > ${carouselAt60.scrollLeft + 80}`
  );
  await clickButtonByText("ks-vl-panel-carousel", "Start");
  await waitForCondition(
    cdp,
    "Horizontal Carousel returned to Start (scrollLeft === 0)",
    () => document.querySelector('[data-testid="ks-vl-carousel-list"]')?.scrollLeft === 0
  );
  console.log(`    PASS Horizontal Carousel (120 slides, Card #60 scrollLeft=${Math.round(carouselAt60.scrollLeft)}, horizontal gesture + Start OK)`);

  // 3. Masonry Waterfall
  await clickElement(cdp, findByTestId("ks-vl-demo-masonry"), "Switch to Masonry Waterfall demo");
  await waitForCondition(
    cdp,
    "Masonry Waterfall mounted with multi-column non-zero tiles",
    () => {
      const tiles = Array.from(document.querySelectorAll('[data-testid^="ks-vl-masonry-item-"]'));
      return tiles.length >= 6 && new Set(tiles.map((t) => Math.round(t.getBoundingClientRect().left / 10))).size >= 2;
    }
  );
  await scrollCardIntoView();

  const checkMasonryGeom = async (label) => {
    const geom = await evalJs(
      cdp,
      `(() => {
        const list = document.querySelector('[data-testid="ks-vl-masonry"]');
        const tiles = Array.from(document.querySelectorAll('[data-testid^="ks-vl-masonry-item-"]')).map((el) => {
          const r = el.getBoundingClientRect();
          return { tid: el.getAttribute('data-testid'), left: r.left, right: r.right, top: r.top, bottom: r.bottom, h: r.height };
        });
        const overlaps = [];
        for (let i = 0; i < tiles.length; i++) {
          for (let j = i + 1; j < tiles.length; j++) {
            const a = tiles[i], b = tiles[j];
            if (!(a.right <= b.left + 1 || b.right <= a.left + 1 || a.bottom <= b.top + 1 || b.bottom <= a.top + 1)) {
              overlaps.push([a.tid, b.tid]);
            }
          }
        }
        const r = list.getBoundingClientRect();
        return {
          count: tiles.length,
          cols: new Set(tiles.map((t) => Math.round(t.left / 10))).size,
          heights: new Set(tiles.map((t) => Math.round(t.h))).size,
          overlaps,
          scrollTop: list.scrollTop,
          cx: r.left + r.width / 2,
          cy: r.top + r.height / 2,
        };
      })()`
    );
    if (geom.cols < 2 || geom.heights < 3 || geom.overlaps.length > 0 || geom.count < 6) {
      throw new Error(`Masonry Waterfall (${label}) geometry invalid: ${JSON.stringify(geom)}`);
    }
    return geom;
  };
  const masonryInit = await checkMasonryGeom("initial");
  await capturePng(cdp, qaDir, "desktop-05e-vl-masonry");

  await scrollGesture(cdp, masonryInit.cx, masonryInit.cy, { yDistance: -340 });
  await waitForCondition(
    cdp,
    "Masonry Waterfall scrolled down",
    () => (document.querySelector('[data-testid="ks-vl-masonry"]')?.scrollTop || 0) > 150
  );
  const masonryScrolled = await checkMasonryGeom("scrolled");
  console.log(`    PASS Masonry Waterfall (${masonryInit.cols} cols, ${masonryInit.heights} distinct tile heights, 0 overlaps at top & scrollTop=${Math.round(masonryScrolled.scrollTop)})`);

  // 4. Composable SliverScrollView + Pushing Sticky Headers
  await clickElement(cdp, findByTestId("ks-vl-demo-slivers"), "Switch to Slivers + Sticky demo");
  await waitForCondition(
    cdp,
    "SliverScrollView mounted with Hero Banner & Grid Cards",
    () => {
      const txt = document.querySelector('[data-testid="ks-vl-slivers"]')?.textContent || "";
      return txt.includes("Hero Banner Sliver") && txt.includes("Grid Card #0");
    }
  );
  await scrollCardIntoView();

  const sliverInit = await evalJs(
    cdp,
    `(() => {
      const overlay = document.querySelector('[data-testid="ks-vl-slivers-sticky-overlay"]');
      const gridItems = Array.from(document.querySelectorAll('[data-testid^="ks-vl-slivers-sliver-3-item-"]')).map((el) => el.getBoundingClientRect());
      let overlaps = 0;
      for (let i = 0; i < gridItems.length; i++) {
        for (let j = i + 1; j < gridItems.length; j++) {
          const a = gridItems[i], b = gridItems[j];
          if (!(a.right <= b.left + 1 || b.right <= a.left + 1 || a.bottom <= b.top + 1 || b.bottom <= a.top + 1)) overlaps++;
        }
      }
      return {
        overlayPe: overlay ? getComputedStyle(overlay).pointerEvents : null,
        gridCols: new Set(gridItems.map((g) => Math.round(g.left / 10))).size,
        overlaps,
      };
    })()`
  );
  if (sliverInit.overlayPe !== "none" || sliverInit.gridCols !== 2 || sliverInit.overlaps !== 0) {
    throw new Error(`SliverScrollView initial layout invalid: ${JSON.stringify(sliverInit)}`);
  }

  const scrollSliversTo = (y) =>
    evalJs(cdp, `(() => { const s = document.querySelector('[data-testid="ks-vl-slivers"]'); s.scrollTop = ${y}; s.dispatchEvent(new Event('scroll')); })()`);

  await scrollSliversTo(120);
  await waitForCondition(cdp, "SliverScrollView pinned Section 1 sticky header", () => Boolean(document.querySelector('[data-testid="ks-vl-slivers-sticky-2"]')));
  const sliverSec1 = await evalJs(
    cdp,
    `(() => {
      const s = document.querySelector('[data-testid="ks-vl-slivers"]');
      const sr = s.getBoundingClientRect();
      const overlay = document.querySelector('[data-testid="ks-vl-slivers-sticky-overlay"]');
      const h1 = document.querySelector('[data-testid="ks-vl-slivers-sticky-2"]');
      return {
        overlayPe: getComputedStyle(overlay).pointerEvents,
        h1RelTop: h1.getBoundingClientRect().top - sr.top,
        hitIsOverlay: document.elementFromPoint(sr.left + sr.width / 2, sr.top + 90) === overlay,
      };
    })()`
  );
  if (sliverSec1.overlayPe !== "none" || sliverSec1.hitIsOverlay || Math.abs(sliverSec1.h1RelTop) > 3.0) {
    throw new Error(`SliverScrollView Section 1 pin check failed: ${JSON.stringify(sliverSec1)}`);
  }

  // Push transition zone (Section 2 at y=340 pushes 32px Section 1 up by -16px at scrollTop=324).
  await scrollSliversTo(324);
  await waitForCondition(
    cdp,
    "SliverScrollView Section 1 smoothly pushed upward by Section 2",
    () => {
      const s = document.querySelector('[data-testid="ks-vl-slivers"]');
      const h1 = document.querySelector('[data-testid="ks-vl-slivers-sticky-2"]');
      if (!s || !h1) return false;
      const relTop = h1.getBoundingClientRect().top - s.getBoundingClientRect().top;
      return relTop < -6 && relTop > -30;
    }
  );
  await capturePng(cdp, qaDir, "desktop-05f-vl-slivers-push");

  await scrollSliversTo(440);
  await waitForCondition(
    cdp,
    "SliverScrollView pinned Section 2 sticky header",
    () => {
      const s = document.querySelector('[data-testid="ks-vl-slivers"]');
      const h2 = document.querySelector('[data-testid="ks-vl-slivers-sticky-4"]');
      return Boolean(s && h2 && Math.abs(h2.getBoundingClientRect().top - s.getBoundingClientRect().top) <= 3.0);
    }
  );
  const sliverSec2 = await evalJs(
    cdp,
    `(() => {
      const s = document.querySelector('[data-testid="ks-vl-slivers"]');
      const sr = s.getBoundingClientRect();
      const overlay = document.querySelector('[data-testid="ks-vl-slivers-sticky-overlay"]');
      return {
        h1Present: Boolean(document.querySelector('[data-testid="ks-vl-slivers-sticky-2"]')),
        hitIsOverlay: document.elementFromPoint(sr.left + sr.width / 2, sr.top + 90) === overlay,
        hasSliverRows: (s.textContent || '').includes('Sliver Row #'),
      };
    })()`
  );
  if (sliverSec2.hitIsOverlay || !sliverSec2.hasSliverRows || sliverSec2.h1Present) {
    throw new Error(`SliverScrollView Section 2 pin check failed: ${JSON.stringify(sliverSec2)}`);
  }
  await capturePng(cdp, qaDir, "desktop-05g-vl-slivers-sec2");
  console.log("    PASS SliverScrollView (2-col grid, StickyMode::Push transition verified, Section 2 pinned, 0 pointer blocking)");

  // 5. Un-Inverted Streaming Chat (`InitialAnchor::End` + `StickToEnd`)
  await clickElement(cdp, findByTestId("ks-vl-demo-chat"), "Switch to Streaming Chat demo");
  await waitForCondition(
    cdp,
    "Streaming Chat settled at end with Message #24 visible and Stuck to End",
    () => {
      const panel = document.querySelector('[data-testid="ks-vl-panel-chat"]');
      const list = document.querySelector('[data-testid="ks-vl-chat-list"]');
      if (!panel || !list) return false;
      const dist = list.scrollHeight - list.scrollTop - list.clientHeight;
      return list.scrollTop > 200 && dist <= 36 && (list.textContent || "").includes("Message #24") && (panel.textContent || "").includes("Stuck to End");
    }
  );
  await scrollCardIntoView();

  await clickElement(cdp, findByTestId("ks-vl-chat-append"), "Append streamed reply #25");
  await clickElement(cdp, findByTestId("ks-vl-chat-append"), "Append streamed reply #26");
  await waitForCondition(
    cdp,
    "Streaming Chat stayed stuck to end after appending replies #25 & #26",
    () => {
      const panel = document.querySelector('[data-testid="ks-vl-panel-chat"]');
      const list = document.querySelector('[data-testid="ks-vl-chat-list"]');
      if (!panel || !list) return false;
      const dist = list.scrollHeight - list.scrollTop - list.clientHeight;
      return dist <= 36 && (list.textContent || "").includes("Streamed reply #26") && (panel.textContent || "").includes("Stuck to End");
    }
  );
  await capturePng(cdp, qaDir, "desktop-05h-vl-chat");

  const chatRect = await evalJs(
    cdp,
    `(() => { const r = document.querySelector('[data-testid="ks-vl-chat-list"]').getBoundingClientRect(); return { cx: r.left + r.width / 2, cy: r.top + r.height / 2 }; })()`
  );
  await scrollGesture(cdp, chatRect.cx, chatRect.cy, { yDistance: 260 });
  await waitForCondition(
    cdp,
    "Streaming Chat disengaged StickToEnd after wheel-up",
    () => (document.querySelector('[data-testid="ks-vl-panel-chat"]')?.textContent || "").includes("Scrolled Up")
  );
  const chatUpTop = await evalJs(cdp, `document.querySelector('[data-testid="ks-vl-chat-list"]').scrollTop`);
  await clickElement(cdp, findByTestId("ks-vl-chat-append"), "Append reply #27 while scrolled up");
  await new Promise((r) => setTimeout(r, 120));
  const chatAfterUp = await evalJs(
    cdp,
    `({ scrollTop: document.querySelector('[data-testid="ks-vl-chat-list"]').scrollTop, badgeUp: (document.querySelector('[data-testid="ks-vl-panel-chat"]')?.textContent || '').includes('Scrolled Up') })`
  );
  if (!chatAfterUp.badgeUp || Math.abs(chatAfterUp.scrollTop - chatUpTop) > 4.0) {
    throw new Error(`Streaming Chat yanked scrollTop when StickToEnd was disengaged: before=${chatUpTop} after=${JSON.stringify(chatAfterUp)}`);
  }
  console.log("    PASS Streaming Chat (InitialAnchor::End, StickToEnd stayed pinned on append, disengaged cleanly on wheel-up)");

  // 6. Recycled 100k List (O(viewport) DOM count, zero leak)
  await clickElement(cdp, findByTestId("ks-vl-demo-recycled"), "Switch to Recycled 100k demo");
  await waitForCondition(
    cdp,
    "Recycled 100k mounted with Row #00000",
    () => (document.querySelector('[data-testid="ks-vl-recycled-list"]')?.textContent || "").includes("Recycled Row #00000")
  );
  await scrollCardIntoView();

  const readRecycled = () =>
    evalJs(
      cdp,
      `(() => {
        const list = document.querySelector('[data-testid="ks-vl-recycled-list"]');
        const epochs = Array.from((list.textContent || '').matchAll(/epoch (\\d+)/g)).map((m) => Number(m[1]));
        return {
          slotCount: document.querySelectorAll('[data-testid^="ks-vl-recycled-list-slot-"]').length,
          totalNodes: list.querySelectorAll('*').length,
          maxEpoch: epochs.length ? Math.max(...epochs) : 0,
        };
      })()`
    );
  const recycledInit = await readRecycled();
  if (!(recycledInit.slotCount >= 4 && recycledInit.slotCount <= 36)) {
    throw new Error(`Recycled 100k initial slot count not O(viewport): ${JSON.stringify(recycledInit)}`);
  }

  await clickButtonByText("ks-vl-panel-recycled", "Jump #50k");
  await waitForCondition(
    cdp,
    "Recycled 100k jumped to #50,000",
    () => (document.querySelector('[data-testid="ks-vl-recycled-list"]')?.textContent || "").includes("Recycled Row #50000")
  );
  const recycled50k = await readRecycled();
  if (!(recycled50k.slotCount >= 4 && recycled50k.slotCount <= 36) || recycled50k.totalNodes > recycledInit.totalNodes + 40 || recycled50k.maxEpoch < 1) {
    throw new Error(`Recycled 100k leaked DOM nodes or did not recycle at #50k: init=${JSON.stringify(recycledInit)} mid=${JSON.stringify(recycled50k)}`);
  }
  await capturePng(cdp, qaDir, "desktop-05i-vl-recycled");

  await clickButtonByText("ks-vl-panel-recycled", "Jump #99,999");
  await waitForCondition(
    cdp,
    "Recycled 100k jumped to #99,999",
    () => (document.querySelector('[data-testid="ks-vl-recycled-list"]')?.textContent || "").includes("Recycled Row #99999")
  );
  const recycledEnd = await readRecycled();
  if (!(recycledEnd.slotCount >= 4 && recycledEnd.slotCount <= 36)) {
    throw new Error(`Recycled 100k slot count not O(viewport) at #99,999: ${JSON.stringify(recycledEnd)}`);
  }
  console.log(`    PASS Recycled 100k List (slots init=${recycledInit.slotCount} / #50k=${recycled50k.slotCount} / #99,999=${recycledEnd.slotCount}, maxEpoch=${recycled50k.maxEpoch}, 0 DOM leak)`);

  const roWarnings = await evalJs(cdp, `window.__nvRoLoopWarnings || []`);
  if (roWarnings.length > 0) {
    throw new Error(`Detected ResizeObserver loop warnings/errors: ${JSON.stringify(roWarnings)}`);
  }
}
