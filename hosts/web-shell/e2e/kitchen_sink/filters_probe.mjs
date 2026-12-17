// Live check of the kitchen-sink Filters card in headless Chrome: computed `filter` /
// `backdrop-filter`, mid-transition values, scrubbing, and screenshots.
// Usage: node hosts/web-shell/e2e/kitchen_sink/filters_probe.mjs <out-dir>
import fs from "node:fs";
import path from "node:path";
import { connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome } from "../cdp.mjs";
import { WEB_SHELL_DIR, clickElement, findByTestId, waitForCondition } from "../helpers.mjs";
import { setViewport } from "./helpers.mjs";

const out = process.argv[2] || "/tmp/nv-filters";
fs.mkdirSync(out, { recursive: true });
const { server, port } = await startStaticServer(WEB_SHELL_DIR);
const chrome = await launchHeadlessChrome(findChromeBinary());
const cdp = await connectFirstPage(chrome);
const shot = async (name) => {
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(out, `${name}.png`), Buffer.from(data, "base64"));
};
const css = (tid, prop) =>
  evalJs(cdp, `getComputedStyle(document.querySelector('[data-testid="${tid}"]')).getPropertyValue('${prop}')`);
const log = (...a) => console.log(...a);
try {
  await setViewport(cdp, 1280, 900, false);
  await cdp.send("Page.navigate", { url: `http://127.0.0.1:${port}/?app=kitchen-sink&ws=off&reset=1` });
  await waitForCondition(cdp, "nav", () => Boolean(document.querySelector('[data-testid="ks-nav-motion"]')), 60000);
  await clickElement(cdp, findByTestId("ks-nav-motion"), "Motion");
  await waitForCondition(cdp, "card", () => Boolean(document.querySelector('[data-testid="ks-filters-card"]')));
  await evalJs(cdp, `document.querySelector('[data-testid="ks-filters-card"]').scrollIntoView({block: 'start'})`);
  await new Promise((r) => setTimeout(r, 400));
  log("initial filter:", await css("ks-filter-tile", "filter"));
  log("initial transition:", await css("ks-filter-tile", "transition"));
  await shot("01-none");
  for (const chip of ["blur", "hue"]) {
    await clickElement(cdp, findByTestId(`ks-filter-${chip}`), chip);
  }
  await new Promise((r) => setTimeout(r, 250));
  log("mid filter:", await css("ks-filter-tile", "filter"));
  log("mid backdrop:", await css("ks-backdrop-glass", "backdrop-filter"));
  await shot("02-blur-hue-mid");
  await new Promise((r) => setTimeout(r, 700));
  log("end filter:", await css("ks-filter-tile", "filter"));
  await shot("03-blur-hue-end");
  for (const chip of ["saturation", "contrast", "brightness", "invert"]) {
    await clickElement(cdp, findByTestId(`ks-filter-${chip}`), chip);
  }
  await new Promise((r) => setTimeout(r, 900));
  log("all filter:", await css("ks-filter-tile", "filter"));
  log("glass backdrop:", await css("ks-backdrop-glass", "backdrop-filter"));
  await shot("04-all");
  await clickElement(cdp, findByTestId("ks-filter-blur"), "blur off");
  await new Promise((r) => setTimeout(r, 900));
  await shot("05-all-but-blur");
  log("scrub filter at 0:", await css("ks-filter-scrub-tile", "filter"));
  log("sticker filter:", await css("ks-filter-sticker", "filter"));
  await evalJs(cdp, `document.querySelector('[data-testid="ks-filter-sticker"]').scrollIntoView({block: 'center'})`);
  await new Promise((r) => setTimeout(r, 300));
  await shot("06-sticker");
  await clickElement(cdp, findByTestId("ks-filter-motion"), "motion");
  await new Promise((r) => setTimeout(r, 200));
  log("motion mid filter:", await css("ks-filter-tile", "filter"));
  await evalJs(cdp, `document.querySelector('[data-testid="ks-filter-tile"]').scrollIntoView({block: 'center'})`);
  await shot("07-motion-mid");
  await new Promise((r) => setTimeout(r, 900));
  log("motion end filter:", await css("ks-filter-tile", "filter"));
  await shot("08-motion-end");
} finally {
  await stopChrome(chrome);
  server.close();
}
