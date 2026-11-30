/**
 * Kitchen Sink Vector Graphics section (`nve.svg` on the web backend): every node is a real
 * inline SVG-namespace <svg> with painted paths at its authored size, fill rules reach the
 * markup, and theme tones retint the icon strokes live.
 */

import { capturePng } from "./kitchen_sink_behavioral.mjs";

const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;

export async function runVectorSectionSuite({ cdp, evalJs, waitForCondition, clickElement, qaDir = process.env.NVE_KS_QA_DIR || "" }) {
  await clickElement(cdp, findByTestId("ks-nav-vector"), "Navigate to Vector section");
  await waitForCondition(cdp, "Vector section mounted", () => Boolean(document.querySelector('[data-testid="section-vector"]')));
  const report = await evalJs(
    cdp,
    `(() => {
      const svgs = [...document.querySelectorAll('#app [data-testid="section-vector"] svg[data-testid^="ks-svg-"]')];
      const bad = svgs.filter((s) => s.namespaceURI !== 'http://www.w3.org/2000/svg' || !s.getAttribute('viewBox') || s.querySelectorAll('path').length === 0)
        .map((s) => s.dataset.testid);
      const size = (tid) => { const r = document.querySelector('[data-testid="' + tid + '"]').getBoundingClientRect(); return [r.width, r.height]; };
      return { count: svgs.length, bad, icon: size('ks-svg-icon-house'), wide: size('ks-svg-meet-wide'), s64: size('ks-svg-size-64'),
               evenodd: document.querySelectorAll('[data-testid="ks-svg-star-evenodd"] path[fill-rule="evenodd"]').length,
               nonzero: document.querySelectorAll('[data-testid="ks-svg-star-nonzero"] path[fill-rule]').length,
               stroke: document.querySelector('[data-testid="ks-svg-icon-house"] path').getAttribute('stroke'),
               mixed: ['text', 'accent', 'success'].map((t) => [...document.querySelectorAll('[data-testid="ks-svg-mixed-' + t + '"] path')]
                 .map((p) => [p.getAttribute('fill'), p.getAttribute('stroke')])) };
    })()`
  );
  if (report.count !== 36 || report.bad.length > 0) {
    throw new Error(`Vector section: expected 36 painted inline <svg>, got ${JSON.stringify(report)}`);
  }
  // Mixed paints: the tint reaches the currentColor outline and 25 % body, never the red badge.
  const badges = report.mixed.map((paths) => paths.filter(([fill]) => fill === "#ef4444").length);
  const outlines = new Set(report.mixed.map((paths) => paths[0][1]));
  const bodies = report.mixed.map((paths) => paths[1][0]);
  if (`${badges}` !== "1,1,1" || outlines.size !== 3 || !bodies.every((f) => /^rgba\(\d+,\d+,\d+,0\.25\d*\)$/.test(f))) {
    throw new Error(`Vector section: currentColor vs fixed paints wrong ${JSON.stringify(report.mixed)}`);
  }
  if (`${report.icon}` !== "24,24" || `${report.wide}` !== "168,56" || `${report.s64}` !== "64,64" || report.evenodd !== 1 || report.nonzero !== 0) {
    throw new Error(`Vector section: wrong svg geometry or fill rule ${JSON.stringify(report)}`);
  }
  await clickElement(cdp, findByTestId("ks-svg-tone-danger"), "Retint icons with the danger tone");
  await waitForCondition(
    cdp,
    "Icon strokes follow the selected tone",
    `() => [...document.querySelectorAll('[data-testid^="ks-svg-icon-"] path')].every((p) => p.getAttribute('stroke') !== ${JSON.stringify(report.stroke)})`
  );
  await clickElement(cdp, findByTestId("ks-svg-tone-text"), "Restore the theme-text tone");
  await waitForCondition(
    cdp,
    "Icon strokes back on the theme-text tone",
    `() => document.querySelector('[data-testid="ks-svg-icon-house"] path').getAttribute('stroke') === ${JSON.stringify(report.stroke)}`
  );
  await evalJs(cdp, `document.querySelector('[data-testid="section-vector"]').scrollIntoView({ block: 'start' })`);
  await capturePng(cdp, qaDir, "desktop-06b-vector");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-svg-fill-rule-card"]').scrollIntoView({ block: 'start' })`);
  await capturePng(cdp, qaDir, "desktop-06c-vector-lower");
}
