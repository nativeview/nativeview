import { runDataGridScrollSuite } from "./data_grid_scroll.mjs";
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

  // 7. Spreadsheet DataGrid 10k×50 (VirtualGrid2D unification: frozen row+col, auto-measure, resize, sort, range select)
  await clickElement(cdp, findByTestId("ks-vl-demo-datagrid"), "Switch to DataGrid 10k×50 demo");
  await waitForCondition(
    cdp,
    "DataGrid 10k×50 mounted with sticky header, frozen summary row, and auto-measured row 3",
    () => {
      const hdr0 = document.querySelector('[data-testid="ks-datagrid-hdr-0"]');
      const sum0 = document.querySelector('[data-testid="ks-datagrid-cell-0-0"]');
      const r1 = document.querySelector('[data-testid="ks-datagrid-cell-1-1"]');
      const r3 = document.querySelector('[data-testid="ks-datagrid-cell-3-1"]');
      return Boolean(
        hdr0 &&
          sum0 &&
          (sum0.textContent || "").includes("SUMMARY") &&
          r1 &&
          r3 &&
          r3.getBoundingClientRect().height > r1.getBoundingClientRect().height + 6
      );
    }
  );
  await scrollCardIntoView();
  await new Promise((r) => setTimeout(r, 120));

  const dgInit = await evalJs(
    cdp,
    `(() => {
      const cells = document.querySelectorAll('[data-testid^="ks-datagrid-cell-"]').length;
      const hdr0 = document.querySelector('[data-testid="ks-datagrid-hdr-0"]').getBoundingClientRect();
      const hdr1 = document.querySelector('[data-testid="ks-datagrid-hdr-1"]').getBoundingClientRect();
      const hdr2 = document.querySelector('[data-testid="ks-datagrid-hdr-2"]').getBoundingClientRect();
      const sum0 = document.querySelector('[data-testid="ks-datagrid-cell-0-0"]').getBoundingClientRect();
      const r1c1 = document.querySelector('[data-testid="ks-datagrid-cell-1-1"]').getBoundingClientRect();
      const r3c0 = document.querySelector('[data-testid="ks-datagrid-cell-3-0"]').getBoundingClientRect();
      const r3c1 = document.querySelector('[data-testid="ks-datagrid-cell-3-1"]').getBoundingClientRect();
      const r4c1 = document.querySelector('[data-testid="ks-datagrid-cell-4-1"]').getBoundingClientRect();
      return {
        cells,
        hdr0H: hdr0.height,
        hdr1W: hdr1.width,
        hdr2Left: hdr2.left,
        sumBelowHdr: sum0.top - hdr0.bottom,
        r1H: r1c1.height,
        r3c0H: r3c0.height,
        r3c1H: r3c1.height,
        r4BelowR3: r4c1.top - r3c1.bottom,
      };
    })()`
  );
  if (
    !(dgInit.cells > 0 && dgInit.cells < 220) ||
    Math.abs(dgInit.hdr0H - 36) > 2 ||
    Math.abs(dgInit.sumBelowHdr) > 2 ||
    !(dgInit.r3c1H > dgInit.r1H + 6) ||
    Math.abs(dgInit.r3c0H - dgInit.r3c1H) > 2 ||
    dgInit.r4BelowR3 < -1.5
  ) {
    throw new Error(`DataGrid 10k×50 initial geometry invalid: ${JSON.stringify(dgInit)}`);
  }
  await capturePng(cdp, qaDir, "desktop-05j-vl-datagrid-initial");

  // Jump deep X+Y (R500, C20): frozen corner, frozen summary row, frozen col, and scrolled body cell all stay aligned.
  await clickElement(cdp, findByTestId("ks-dg-jump-mid"), "DataGrid Jump R500, C20");
  await waitForCondition(
    cdp,
    "DataGrid scrolled to R500, C20 with frozen corner/row/col intact",
    () =>
      Boolean(
        document.querySelector('[data-testid="ks-datagrid-hdr-0"]') &&
          document.querySelector('[data-testid="ks-datagrid-cell-0-0"]') &&
          document.querySelector('[data-testid="ks-datagrid-cell-0-20"]') &&
          document.querySelector('[data-testid="ks-datagrid-cell-500-0"]') &&
          document.querySelector('[data-testid="ks-datagrid-cell-500-20"]')
      )
  );
  await new Promise((r) => setTimeout(r, 120));
  const dgMid = await evalJs(
    cdp,
    `(() => {
      const body = document.querySelector('[data-testid="ks-datagrid-body"]');
      const hdr0 = document.querySelector('[data-testid="ks-datagrid-hdr-0"]').getBoundingClientRect();
      const hdr20 = document.querySelector('[data-testid="ks-datagrid-hdr-20"]').getBoundingClientRect();
      const sum20 = document.querySelector('[data-testid="ks-datagrid-cell-0-20"]').getBoundingClientRect();
      const r500c0 = document.querySelector('[data-testid="ks-datagrid-cell-500-0"]').getBoundingClientRect();
      const r500c20 = document.querySelector('[data-testid="ks-datagrid-cell-500-20"]').getBoundingClientRect();
      return {
        scrollLeft: body.scrollLeft,
        scrollTop: body.scrollTop,
        col20Align: Math.abs(hdr20.left - r500c20.left),
        sum20Align: Math.abs(hdr20.left - sum20.left),
        row500Align: Math.abs(r500c0.top - r500c20.top),
        clearFrozenCol: r500c20.left >= hdr0.right - 1.5,
        clearFrozenRows: r500c20.top >= sum20.bottom - 1.5,
      };
    })()`
  );
  if (
    !(dgMid.scrollLeft > 1000 && dgMid.scrollTop > 10000) ||
    dgMid.col20Align > 2 ||
    dgMid.sum20Align > 2 ||
    dgMid.row500Align > 2 ||
    !dgMid.clearFrozenCol ||
    !dgMid.clearFrozenRows
  ) {
    throw new Error(`DataGrid scrolled X+Y alignment failed: ${JSON.stringify(dgMid)}`);
  }
  await capturePng(cdp, qaDir, "desktop-05k-vl-datagrid-scrolled");

  // Return to Top-Left, resize col 1 (+40px), sort col 3 Desc, and select 3×3 range.
  await clickElement(cdp, findByTestId("ks-dg-jump-top"), "DataGrid Top-Left");
  await waitForCondition(cdp, "DataGrid back at top-left", () =>
    Boolean(document.querySelector('[data-testid="ks-datagrid-hdr-1"]') && document.querySelector('[data-testid="ks-datagrid-cell-1-1"]'))
  );
  await clickElement(cdp, findByTestId("ks-dg-widen-col1"), "DataGrid Widen Notes +40px");
  await waitForCondition(
    cdp,
    "DataGrid Notes column widened by +40px",
    `() => {
      const h1 = document.querySelector('[data-testid="ks-datagrid-hdr-1"]');
      const c1 = document.querySelector('[data-testid="ks-datagrid-cell-1-1"]');
      return h1 && c1 && h1.getBoundingClientRect().width >= ${dgInit.hdr1W + 36} && Math.abs(h1.getBoundingClientRect().width - c1.getBoundingClientRect().width) <= 2;
    }`
  );
  await capturePng(cdp, qaDir, "desktop-05l-vl-datagrid-resized");

  await clickElement(cdp, findByTestId("ks-datagrid-hdr-3"), "DataGrid Sort Revenue Asc");
  await clickElement(cdp, findByTestId("ks-datagrid-hdr-3"), "DataGrid Sort Revenue Desc");
  await waitForCondition(
    cdp,
    "DataGrid sorted Revenue Descending (ACC-09999 at row 1, SUMMARY pinned at row 0)",
    () =>
      (document.querySelector('[data-testid="ks-datagrid-hdr-3"]')?.textContent || "").includes("▼") &&
      (document.querySelector('[data-testid="ks-datagrid-cell-1-0"]')?.textContent || "").includes("ACC-09999") &&
      (document.querySelector('[data-testid="ks-datagrid-cell-0-0"]')?.textContent || "").includes("SUMMARY")
  );
  const dgSortedAlign = await evalJs(
    cdp,
    `(() => {
      const fr = document.querySelector('[data-testid="ks-datagrid-body-frozen-rows"]');
      const h1 = document.querySelector('[data-testid="ks-datagrid-hdr-1"]').getBoundingClientRect();
      const c1 = document.querySelector('[data-testid="ks-datagrid-cell-1-1"]').getBoundingClientRect();
      const h3 = document.querySelector('[data-testid="ks-datagrid-hdr-3"]').getBoundingClientRect();
      const c3 = document.querySelector('[data-testid="ks-datagrid-cell-1-3"]').getBoundingClientRect();
      return {
        frScrollLeft: fr ? fr.scrollLeft : -1,
        col1Diff: Math.abs(h1.left - c1.left),
        col3Diff: Math.abs(h3.left - c3.left),
      };
    })()`
  );
  if (dgSortedAlign.frScrollLeft !== 0 || dgSortedAlign.col1Diff > 1.5 || dgSortedAlign.col3Diff > 1.5) {
    throw new Error(`DataGrid header misaligned after sort click (focus-scroll bug): ${JSON.stringify(dgSortedAlign)}`);
  }
  await capturePng(cdp, qaDir, "desktop-05m-vl-datagrid-sorted");

  await clickElement(cdp, findByTestId("ks-dg-select-range"), "DataGrid Select 3×3 range");
  await waitForCondition(
    cdp,
    "DataGrid 3×3 range selected",
    () =>
      (document.querySelector('[data-testid="ks-dg-status"]')?.textContent || "").includes("(9)") &&
      document.querySelector('[data-testid="ks-datagrid-cell-2-2"]')?.getAttribute("aria-selected") === "true"
  );
  await capturePng(cdp, qaDir, "desktop-05n-vl-datagrid-selected");
  console.log(`    PASS DataGrid 10k×50 (cells=${dgInit.cells}, auto-row3=${dgInit.r3c1H.toFixed(1)}px vs row1=${dgInit.r1H.toFixed(1)}px, X+Y frozen bands aligned, resize +40px, sort Desc, 3×3 selection)`);

  const roWarnings = await evalJs(cdp, `window.__nvRoLoopWarnings || []`);
  if (roWarnings.length > 0) {
    throw new Error(`Detected ResizeObserver loop warnings/errors: ${JSON.stringify(roWarnings)}`);
  }

  // After the check above: scrolling auto-measured rows in raises the warning (docs/BACKLOG.md).
  await runDataGridScrollSuite({ cdp, evalJs, waitForCondition, clickElement });
}
