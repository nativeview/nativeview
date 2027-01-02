/**
 * What the base rules of the web backend cost while the table scrolls.
 *
 * Milliseconds say nothing on a busy machine, so the page is its own measure: the same wheel turns on the page as it is,
 * and with a rule that is known to be expensive. `inherit` of a property that does not inherit by itself, on every
 * element, makes the browser compute each element anew instead of reusing what it knows of its siblings. With a rule like
 * that among the base rules, both cost the same.
 */

import { expect } from "./collection_helpers.mjs";

const EXPENSIVE = `@layer nv-base { :where(.nv) { text-decoration-color: inherit; text-decoration-style: inherit; text-decoration-thickness: inherit } }`;
const ROUNDS = 3;
/** The expensive page took 4 to 8 times as long in January 2027. */
const AT_LEAST = 2;

/** Needs the sheet of the lists on the screen, as `runCollectionSuite` leaves it. */
export async function runStyleCostCheck({ cdp, evalJs }) {
  const at = await evalJs(cdp, `(() => {
    const body = document.querySelector('[data-testid="ks-sheet-body"]');
    body.scrollIntoView({ block: 'center' });
    window.__expensive = new CSSStyleSheet();
    window.__expensive.replaceSync(${JSON.stringify(EXPENSIVE)});
    const r = body.getBoundingClientRect();
    return { x: r.left + r.width * 0.6, y: r.top + r.height * 0.5 };
  })()`);
  const spent = async () => {
    const { metrics } = await cdp.send("Performance.getMetrics");
    return metrics.find(({ name }) => name === "RecalcStyleDuration").value * 1000;
  };
  const scroll = async (isExpensive) => {
    await evalJs(cdp, `(() => {
      const others = document.adoptedStyleSheets.filter((sheet) => sheet !== window.__expensive);
      document.adoptedStyleSheets = ${isExpensive} ? [...others, window.__expensive] : others;
      document.querySelector('[data-testid="ks-sheet-body"]').scrollTo(0, 0);
    })()`);
    // The new rule itself and the way back to the top are not part of it.
    await new Promise((r) => setTimeout(r, 700));
    const from = await spent();
    for (let i = 0; i < 12; i++) {
      await cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: 600 });
    }
    await new Promise((r) => setTimeout(r, 700));
    return (await spent()) - from;
  };

  await cdp.send("Performance.enable");
  const [plain, expensive] = [[], []];
  try {
    for (let i = 0; i < ROUNDS; i++) {
      plain.push(await scroll(false));
      expensive.push(await scroll(true));
    }
  } finally {
    await evalJs(cdp, `(() => { document.adoptedStyleSheets = document.adoptedStyleSheets.filter((sheet) => sheet !== window.__expensive); delete window.__expensive; })()`);
    await cdp.send("Performance.disable");
  }
  // The fastest of the rounds is the one that was disturbed least.
  const ratio = Math.min(...expensive) / Math.min(...plain);
  const rounded = { ratio: Number(ratio.toFixed(1)), plain: plain.map(Math.round), expensive: expensive.map(Math.round) };
  expect(ratio >= AT_LEAST, `the base rules let the browser reuse styles: a rule that prevents it costs at least ${AT_LEAST} times as much`, rounded);
  console.log(`    PASS Style cost: scrolling the table is ${rounded.ratio} times as cheap as with a rule that prevents reuse`);
}
