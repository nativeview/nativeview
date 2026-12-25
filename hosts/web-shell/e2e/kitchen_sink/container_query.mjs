/**
 * Live Chrome CDP E2E for CSS `@container` queries (Kitchen Sink Layout section, SplitPane
 * primary pane `ks-cq-pane`, a `container-type: inline-size` box):
 * - Resizing ONLY the container (the viewport stays fixed) reflows `ScaledRow { stack_below_width }`
 *   (row <-> column) and an `.at_container(min_width(320))` card border (1px <-> 2px) through the
 *   browser's native `@container` evaluation.
 * - Zero JS re-render: a `MutationObserver` over the pane subtree records no attribute, class, or
 *   child mutations while the container crosses both breakpoints.
 * - Cascade: the container rules live in `@layer nv-cq` (declared after `nv-m`).
 * - Nested containers: a height query inside an `inline-size` container (itself inside a `size`
 *   container) answers from the outer `size` container, at its exact edge.
 * - A `display: contents` node drops its `@container` `display` rule (it stays `contents`).
 */
export async function runContainerQuerySuite({ cdp, evalJs, waitForCondition, capturePng, qaDir }) {
  console.log("  [Slice 3] CSS @container queries: container-driven reflow with zero JS re-render");
  await waitForCondition(cdp, "ks-cq-pane mounted", () =>
    Boolean(document.querySelector('[data-testid="ks-cq-pane"]'))
  );

  const result = await evalJs(
    cdp,
    `(async () => {
      const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const pane = document.querySelector('[data-testid="ks-cq-pane"]');
      const row = document.querySelector('[data-testid="ks-cq-row"]');
      const badge = document.querySelector('[data-testid="ks-cq-badge"]');
      if (!pane || !row || !badge) return { ok: false, reason: 'missing demo nodes' };
      pane.scrollIntoView({ block: 'center' });
      const layered = [...document.adoptedStyleSheets, ...document.styleSheets]
        .flatMap((s) => { try { return [...s.cssRules]; } catch { return []; } })
        .some((r) => r.cssText.startsWith('@layer nv-cq') && r.cssText.includes('@container (') && r.cssText.includes(' width'));
      const read = () => ({
        containerType: getComputedStyle(pane).containerType,
        rowDir: getComputedStyle(row).flexDirection,
        badgeBorder: parseFloat(getComputedStyle(badge).borderTopWidth) || 0,
        paneW: pane.getBoundingClientRect().width,
      });
      const mutations = [];
      // The stimulus is the pane's own inline \`style\`; anything else is an app re-render.
      const mo = new MutationObserver((list) => {
        for (const m of list) {
          if (!(m.target === pane && m.attributeName === 'style')) mutations.push(m.type);
        }
      });
      const prevWidth = pane.style.width;
      const prevFlex = pane.style.flex;
      pane.style.flex = '0 0 auto';
      mo.observe(pane, { subtree: true, childList: true, characterData: true, attributes: true });
      // Pane padding is 12px per side, so the queried content width is (w - 24)px. The last four
      // widths pin the half-open range syntax at fractional edges in real Blink: ScaledRow stacks
      // for (width < 300px), the card accents for (320px <= width). Blink compares lower bounds
      // with 1/64px LayoutUnit slack (docs/UPSTREAM.md), and newer versions upper bounds as well, so
      // the edges are probed at 319.9px and 300.1px.
      const widths = [400, 260, 400, 323.99, 324.1, 343.9, 344];
      const samples = [];
      for (const w of widths) {
        pane.style.setProperty('width', w + 'px');
        await frame();
        samples.push({ w, ...read() });
      }
      mo.disconnect();
      pane.style.width = prevWidth;
      pane.style.flex = prevFlex;
      await frame();

      const contents = document.querySelector('[data-testid="ks-cq-contents"]');
      const contentsLabel = document.querySelector('[data-testid="ks-cq-contents-label"]');
      const outer = document.querySelector('[data-testid="ks-cq-size"]');
      const inner = document.querySelector('[data-testid="ks-cq-size-inner"]');
      const probe = document.querySelector('[data-testid="ks-cq-size-probe"]');
      if (!contents || !contentsLabel || !outer || !inner || !probe) {
        return { ok: false, reason: 'missing nested/contents demo nodes' };
      }
      const contentsProbe = {
        display: getComputedStyle(contents).display,
        labelH: contentsLabel.getBoundingClientRect().height,
      };
      // min_height(48): the outer size container's 47.9px misses, 48px matches.
      const prevHeight = outer.style.height;
      const heightSamples = [];
      for (const h of [64, 47.9, 48, 40]) {
        outer.style.setProperty('height', h + 'px');
        await frame();
        heightSamples.push({
          h,
          border: parseFloat(getComputedStyle(probe).borderTopWidth) || 0,
          outerType: getComputedStyle(outer).containerType,
          innerType: getComputedStyle(inner).containerType,
        });
      }
      outer.style.height = prevHeight;
      return { ok: true, layered, samples, appMutations: mutations.length, contentsProbe, heightSamples };
    })()`
  );
  if (!result.ok) throw new Error(`@container E2E setup failed: ${JSON.stringify(result)}`);
  const s = result.samples;
  const fail = (msg) => {
    throw new Error(`@container E2E: ${msg}: ${JSON.stringify(result)}`);
  };
  if (!result.layered) fail("no `@layer nv-cq{@container ...}` rule in the live stylesheets");
  if (s[0].containerType !== "inline-size") fail("pane must compute container-type: inline-size");
  if (s[0].rowDir !== "row" || s[2].rowDir !== "row") fail("ScaledRow must stay a row in a 400px container");
  if (s[1].rowDir !== "column") fail("ScaledRow must stack in a 260px container");
  if (s[0].badgeBorder !== 2 || s[2].badgeBorder !== 2) fail("wide container must accent the card (2px)");
  if (s[1].badgeBorder !== 1) fail("narrow container must restore the 1px card border");
  if (s[3].rowDir !== "column" || s[4].rowDir !== "row") {
    fail("(width < 300px) must stack at 299.99px and not at 300.1px");
  }
  if (s[5].badgeBorder !== 1 || s[6].badgeBorder !== 2) {
    fail("(320px <= width) must not match at 319.9px and match at 320px");
  }
  if (result.appMutations > 0) fail("container reflow must not mutate the DOM (zero JS re-render)");
  const c = result.contentsProbe;
  if (c.display !== "contents" || !(c.labelH > 0)) {
    fail("an @container display rule on a display:contents node must be dropped");
  }
  const hs = result.heightSamples;
  if (hs[0].outerType !== "size" || hs[0].innerType !== "inline-size") fail("nested container types");
  if (hs.map((x) => x.border).join() !== "2,1,2,1") {
    fail("height query must answer from the outer size container: (48px <= height) at 64/47.9/48/40px");
  }
  console.log(
    `    ✓ @container reflow: row ${s[0].rowDir}->${s[1].rowDir}->${s[2].rowDir}, ` +
      `border ${s[0].badgeBorder}->${s[1].badgeBorder}->${s[2].badgeBorder}px, ${result.appMutations} app DOM mutations`
  );
  console.log(
    `    ✓ nested size/inline-size height query ${hs.map((x) => `${x.h}px:${x.border}`).join(" ")}; contents keeps display:${c.display}`
  );
  await capturePng(cdp, qaDir, "desktop-05b-container-queries");
}
