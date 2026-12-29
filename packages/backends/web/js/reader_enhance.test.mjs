// `reader_enhance.js` in Chrome: the expanded table and the footnote read at its mark.
// node --test packages/backends/web/js/reader_enhance.test.mjs
import assert from "node:assert/strict";
import fs from "node:fs";
import { after, before, test } from "node:test";

import { CdpClient, createPageTarget, evalJs, launchHeadlessChrome, navigateAndWait, stopChrome } from "../../../../scripts/e2e/chrome_cdp.mjs";

const source = fs.readFileSync(new URL("./reader_enhance.js", import.meta.url), "utf8");
const script = source.replace(/^[\s\S]*?export default /, "").replace(/;\s*$/, "");
const table = (id, attributes) =>
  `<figure id="${id}" data-nv-bleed-table ${attributes}><button data-nv-bleed-expand>Expand</button><table><tr><td>${id}</td></tr></table></figure>`;
const note = '<a id="mark" href="#fn-1" data-nv-fn-ref="1" aria-label="Note 1">1</a><ul><li id="fn-1" data-nv-fn-item="1">Words of the note</li></ul>';
const html = `<!doctype html><title>t</title>${note}${table("own", 'data-nv-bleed-title="Rates" data-nv-bleed-close-label="Fermer"')}${table("none", "")}<script>(${script})();</script>`;

let chrome;
before(async () => (chrome = await launchHeadlessChrome()));
after(() => stopChrome(chrome));

async function open(prepare = "") {
  const target = await createPageTarget(chrome.debugPort);
  const page = new CdpClient(target.webSocketDebuggerUrl);
  await page.connect();
  for (const domain of ["Page", "Runtime"]) await page.send(`${domain}.enable`);
  await navigateAndWait(page, `data:text/html;charset=utf-8,${encodeURIComponent(`<script>${prepare}</script>${html}`)}`);
  return (js) => evalJs(page, js);
}

test("an expanded table and the button closing it have the names the page gives, and the focus goes back", async () => {
  const run = await open();
  for (const [id, title, close] of [["own", "Rates", "Fermer"], ["none", "Table", "Close"]]) {
    const seen = await run(`(async () => {
      const open = document.querySelector("#${id} button");
      open.click();
      const dialog = document.querySelector("dialog[open]");
      const close = dialog.querySelector("button");
      const name = document.getElementById(dialog.getAttribute("aria-labelledby")).textContent;
      const seen = [name, close.getAttribute("aria-label"), dialog.querySelector("td").textContent, document.activeElement === close];
      close.click();
      await new Promise((done) => setTimeout(done, 50));
      return [...seen, document.querySelector("dialog") === null, document.activeElement === open];
    })()`);
    assert.deepEqual(seen, [title, close, id, true, true, true]);
  }
});

test("a footnote opens at its mark under the name of the mark, and without popovers the link leads to it", async () => {
  // Whether the click still leads on, what is open, and its name.
  const press = `(() => {
    let leads;
    addEventListener("click", (ev) => { leads = !ev.defaultPrevented; ev.preventDefault(); }, { once: true });
    document.querySelector("#mark").click();
    const pop = document.querySelector("[data-nv-fn-popover]");
    return [leads, !!pop && getComputedStyle(pop).display !== "none" && pop.innerText.includes("Words of the note"), pop?.getAttribute("aria-label")];
  })()`;
  assert.deepEqual(await (await open())(press), [false, true, "Note 1"]);
  const [leads] = await (await open("HTMLElement.prototype.showPopover = undefined"))(press);
  assert.equal(leads, true);
});
