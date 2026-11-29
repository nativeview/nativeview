/**
 * Live Chrome CDP E2E for CSS `@container` queries (Kitchen Sink Layout section, SplitPane
 * primary pane `ks-cq-pane`, a `container-type: inline-size` box):
 * - Resizing ONLY the container (the viewport stays fixed) reflows `ScaledRow { stack_below_width }`
 *   (row <-> column) and an `.at_container(min_width(320))` card border (1px <-> 2px) through the
 *   browser's native `@container` evaluation.
 * - Zero JS re-render: a `MutationObserver` over the pane subtree records no attribute, class, or
 *   child mutations while the container crosses both breakpoints.
 * - Cascade: the container rules live in `@layer nve-cq` (declared after `nve-m`).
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
        .some((r) => r.cssText.startsWith('@layer nve-cq') && r.cssText.includes('@container'));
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
      const samples = {};
      for (const w of [400, 260, 400]) {
        pane.style.setProperty('width', w + 'px');
        await frame();
        samples[w + '_' + Object.keys(samples).length] = read();
      }
      mo.disconnect();
      pane.style.width = prevWidth;
      pane.style.flex = prevFlex;
      return { ok: true, layered, samples, appMutations: mutations.length };
    })()`
  );
  if (!result.ok) throw new Error(`@container E2E setup failed: ${JSON.stringify(result)}`);
  const s = Object.values(result.samples);
  const fail = (msg) => {
    throw new Error(`@container E2E: ${msg}: ${JSON.stringify(result)}`);
  };
  if (!result.layered) fail("no `@layer nve-cq{@container ...}` rule in the live stylesheets");
  if (s[0].containerType !== "inline-size") fail("pane must compute container-type: inline-size");
  if (s[0].rowDir !== "row" || s[2].rowDir !== "row") fail("ScaledRow must stay a row in a 400px container");
  if (s[1].rowDir !== "column") fail("ScaledRow must stack in a 260px container");
  if (s[0].badgeBorder !== 2 || s[2].badgeBorder !== 2) fail("wide container must accent the card (2px)");
  if (s[1].badgeBorder !== 1) fail("narrow container must restore the 1px card border");
  if (result.appMutations > 0) fail("container reflow must not mutate the DOM (zero JS re-render)");
  console.log(
    `    ✓ @container reflow: row ${s[0].rowDir}->${s[1].rowDir}->${s[2].rowDir}, ` +
      `border ${s[0].badgeBorder}->${s[1].badgeBorder}->${s[2].badgeBorder}px, ${result.appMutations} app DOM mutations`
  );
  await capturePng(cdp, qaDir, "desktop-05b-container-queries");
}
