// Live check of the kitchen-sink rolling balance (`TransitionText`) in headless Chrome: the label
// assistive technology reads, mid-roll frames, the settled amount, the grouping separator, and
// reduced motion. Writes screenshots of every step.
// Usage: node hosts/web-shell/e2e/kitchen_sink/content_transition_probe.mjs <out-dir>
import fs from "node:fs";
import path from "node:path";
import { connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome } from "../cdp.mjs";
import { WEB_SHELL_DIR, clickElement, findByTestId, waitForCondition } from "../helpers.mjs";
import { setViewport } from "./helpers.mjs";

const out = process.argv[2] || "/tmp/nv-content-transition";
fs.mkdirSync(out, { recursive: true });
const { server, port } = await startStaticServer(WEB_SHELL_DIR);
const chrome = await launchHeadlessChrome(findChromeBinary());
const cdp = await connectFirstPage(chrome);
const BALANCE = "ks-type-balance-tabular";
const shot = async (name) => {
  const rect = JSON.parse(
    await evalJs(cdp, `JSON.stringify(document.querySelector('[data-testid="ks-typography-card"]').getBoundingClientRect())`),
  );
  const clip = { x: rect.x, y: rect.y, width: rect.width, height: Math.min(rect.height, 330), scale: 1 };
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png", clip });
  fs.writeFileSync(path.join(out, `web-${name}.png`), Buffer.from(data, "base64"));
};
const label = () => evalJs(cdp, `document.querySelector('[data-testid="${BALANCE}"]').getAttribute('aria-label')`);
// What each slot shows once settled (its last, entering, glyph), and the number of glyphs on screen.
const shown = () =>
  evalJs(
    cdp,
    `(() => { const row = document.querySelector('[data-testid="${BALANCE}"]');
      return [...row.children].map((slot) => slot.lastElementChild?.textContent.replace(/\\u200b/g, '') ?? '').join(''); })()`,
  );
const glyphs = () =>
  evalJs(cdp, `document.querySelector('[data-testid="${BALANCE}"]').querySelectorAll(':scope > * > *').length`);
const slots = () => evalJs(cdp, `document.querySelector('[data-testid="${BALANCE}"]').children.length`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (cond, msg) => {
  if (!cond) throw new Error(msg);
  console.log("ok:", msg);
};
const press = (id) => clickElement(cdp, findByTestId(id), id);
try {
  await setViewport(cdp, 1280, 900, false);
  const reduced = process.env.NV_REDUCED_MOTION === "1";
  if (reduced) {
    await cdp.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  }
  await cdp.send("Page.navigate", { url: `http://127.0.0.1:${port}/?app=kitchen-sink&ws=off&reset=1` });
  await waitForCondition(cdp, "card", () => Boolean(document.querySelector('[data-testid="ks-typography-card"]')), 60000);
  await evalJs(cdp, `document.querySelector('[data-testid="ks-typography-card"]').scrollIntoView({block: 'start'})`);
  await sleep(500);
  const tag = reduced ? "reduced-" : "";
  check((await label()) === "£32.50", `label is the amount: ${await label()}`);
  check((await shown()) === "£32.50", `characters: ${await shown()}`);
  await shot(`${tag}0-rest`);

  await press("ks-type-add");
  await sleep(40);
  await shot(`${tag}1-early`);
  check((await label()) === "£35.00", `label is the final amount at once: ${await label()}`);
  check((await glyphs()) === (await slots()) + 2, `old and new glyphs of the two changed digits on screen (${await glyphs()})`);
  await sleep(90);
  await shot(`${tag}2-mid`);
  await sleep(900);
  await shot(`${tag}3-done`);
  check((await shown()) === "£35.00", `settled characters: ${await shown()}`);
  check((await glyphs()) === (await slots()), `exits removed (${await glyphs()} glyphs, ${await slots()} slots)`);

  // £999.99 → £1,000.00: a digit and the grouping separator appear.
  for (let i = 0; i < 5; i++) await press("ks-type-next");
  await sleep(1200);
  check((await shown()) === "£999.99", `before grouping: ${await shown()}`);
  await shot(`${tag}4-almost`);
  await press("ks-type-add-penny");
  for (let i = 0; i < 6; i++) {
    await shot(`${tag}5-grouping-mid-${i}`);
    await sleep(40);
  }
  await sleep(1200);
  await shot(`${tag}6-grouping-done`);
  check((await shown()) === "£1,000.00", `grouping: ${await shown()}`);

  // Rapid retargeting: three presses inside one roll settle on the last amount.
  await press("ks-type-spend");
  await sleep(60);
  await press("ks-type-spend");
  await sleep(60);
  await press("ks-type-add");
  await sleep(50);
  await shot(`${tag}7-retarget-mid`);
  await sleep(1500);
  check((await shown()) === "£997.50", `retargeted: ${await shown()}`);
  check((await label()) === "£997.50", `retargeted label: ${await label()}`);
  await shot(`${tag}8-retarget-done`);
} finally {
  cdp.close();
  await stopChrome(chrome);
  server.close();
}
