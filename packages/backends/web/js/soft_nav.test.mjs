// `soft_nav.js` in Chrome: which page changes may be soft, and that nobody loses their place.
// node --test packages/backends/web/js/soft_nav.test.mjs
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import { after, before, test } from "node:test";

import {
  CdpClient,
  collectPageErrors,
  createPageTarget,
  evalJs,
  launchHeadlessChrome,
  navigateAndWait,
  pollUntil,
  sleep,
  stopChrome,
  waitForEvent,
} from "../../../../scripts/e2e/chrome_cdp.mjs";

const source = process.env.NV_SOFT_NAV_JS ?? new URL("./soft_nav.js", import.meta.url);
const script = fs.readFileSync(source, "utf8").replace(/^[\s\S]*?export default /, "").replace(/;\s*$/, "");
const SOFT = `<script data-nv-soft-nav>(${script})();</script>`;
const RUN = 'document.getElementById("state").textContent="alive"';

const links = ["/a", "/b", "/c", "/inline", "/module", "/shadow", "/data", "/theme", "/inline#part"]
  .map((to) => `<a href="${to}">${to}</a> `)
  .join("");
const page = (path, content = "", { head = "", tail = "", soft = true } = {}) => [
  path,
  `<!doctype html><html><head><title>${path}</title>${head}</head><body><main><h1>${path}</h1>${links}${content}</main>` +
    `<p style="height:3000px">long</p>${soft ? SOFT : ""}${tail}</body></html>`,
];
const STATE = '<p id="state">dead</p><p id="part">part</p>';
const PAGES = new Map([
  page("/a"),
  page("/b"),
  page("/c"),
  page("/inline", STATE, { tail: `<script>${RUN}</script>`, soft: false }),
  page("/module", STATE, { head: '<script type="module" src="/program.js"></script>' }),
  page("/island", STATE, { tail: `<script>${RUN}</script>` }),
  page("/shadow", '<div id="host"><template shadowrootmode="open"><p>inside</p></template></div>'),
  page("/data", '<script type="application/json">{}</script><script type="speculationrules">{"prefetch":[]}</script>'),
  page("/theme", "", { head: '<script data-nv-theme>document.documentElement.dataset.theme="other"</script>' }),
]);

let server, base, chrome;
before(async () => {
  server = http.createServer((req, res) => {
    const { pathname } = new URL(req.url, "http://localhost");
    const [type, body] = pathname === "/program.js" ? ["text/javascript", RUN] : ["text/html", PAGES.get(pathname)];
    res.writeHead(body ? 200 : 404, { "content-type": type });
    res.end(body);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  base = `http://127.0.0.1:${server.address().port}`;
  chrome = await launchHeadlessChrome();
});
after(async () => {
  await stopChrome(chrome);
  server.close();
});

/** A tab at `path`. `window.stayed` is lost by a real load. */
async function visit(path) {
  const target = await createPageTarget(chrome.debugPort);
  const cdp = new CdpClient(target.webSocketDebuggerUrl);
  await cdp.connect();
  for (const domain of ["Page", "Runtime"]) await cdp.send(`${domain}.enable`);
  const { pageErrors } = collectPageErrors(cdp);
  const run = (js) => evalJs(cdp, js);
  const shown = (title) =>
    pollUntil(`the page ${title}`, () => run(`document.title === ${JSON.stringify(title)} && document.readyState === "complete"`), {
      swallowErrors: true,
    });
  await navigateAndWait(cdp, base + path);
  await run("window.stayed = true");
  return {
    run,
    shown,
    async click(to, title = to) {
      await run(`document.querySelector('a[href="${to}"]').click()`);
      await shown(title);
    },
    async reload() {
      const loaded = waitForEvent(cdp, "Page.loadEventFired");
      await cdp.send("Page.reload");
      await loaded.promise;
    },
    scroll: (y) => run(`new Promise((done) => { scrollTo(0, ${y}); requestAnimationFrame(() => setTimeout(done, 60)); })`),
    /** The place, once it no longer moves. */
    async place(wanted) {
      await pollUntil(`the place ${wanted}`, () => run(`Math.abs(scrollY - ${wanted}) < 3`), { timeoutMs: 2000 }).catch(() => {});
      await sleep(80);
      assert.equal(Math.round(await run("scrollY")), wanted);
    },
    async leave() {
      assert.deepEqual(pageErrors, []);
      await cdp.send("Page.close").catch(() => {});
      cdp.close();
    },
  };
}
const on = (name, path, steps) =>
  test(name, async () => {
    const tab = await visit(path);
    await steps(tab);
    await tab.leave();
  });
const stayed = (tab) => tab.run("window.stayed === true");

on("pages that are only read change softly, also with data in script elements", "/a", async (tab) => {
  for (const to of ["/b", "/data", "/a"]) await tab.click(to);
  assert.equal(await stayed(tab), true);
});

for (const to of ["/inline", "/module"]) {
  on(`a page that needs its script gets it: ${to}`, "/a", async (tab) => {
    await tab.click(to);
    assert.equal(await tab.run('document.getElementById("state").textContent'), "alive");
  });
}

on("a declarative shadow root is there after the change", "/a", async (tab) => {
  await tab.click("/shadow");
  assert.equal(await tab.run('document.getElementById("host").shadowRoot?.textContent'), "inside");
});

on("a script that outlives pages runs where it has not run yet", "/a", async (tab) => {
  await tab.click("/theme");
  assert.equal(await tab.run("document.documentElement.dataset.theme"), "other");
  // From here on it has.
  await tab.run("window.stayed = true");
  await tab.click("/b");
  await tab.click("/theme");
  assert.equal(await tab.run("document.documentElement.dataset.theme"), "other");
});

on("a page with a script of its own is left by a real load", "/island", async (tab) => {
  await tab.click("/b");
  assert.equal(await stayed(tab), false);
});

on("a page with a script of its own answers for the entries it pushes", "/island", async (tab) => {
  await tab.run('history.pushState({}, "", "/island?tab=2"); history.back()');
  await sleep(250);
  assert.equal(await stayed(tab), true);
  assert.equal(await tab.run('document.getElementById("state").textContent'), "alive");
});

on("a link to a part of a page that needs its script", "/a", async (tab) => {
  await tab.click("/inline#part", "/inline");
  assert.equal(await tab.run('document.getElementById("state").textContent + location.hash'), "alive#part");
});

on("back to an address with a part, whose page needs its script", "/a", async (tab) => {
  // As if the entry had been left softly before the page got its script.
  await tab.run('history.replaceState({ nvIdx: 0 }, "", "/inline#part"); history.pushState({ nvIdx: 1 }, "", "/b"); 0');
  await tab.run('document.querySelector(\'a[href="/c"]\').click()');
  await tab.shown("/c");
  await tab.run("history.go(-2)");
  await tab.shown("/inline");
  assert.equal(await tab.run('document.getElementById("state").textContent'), "alive");
});

on("back and forward find the place in each page", "/a", async (tab) => {
  await tab.scroll(1200);
  await tab.click("/b");
  await tab.place(0);
  await tab.scroll(700);
  await tab.run("history.back()");
  await tab.shown("/a");
  await tab.place(1200);
  await tab.run("history.forward()");
  await tab.shown("/b");
  await tab.place(700);
  assert.equal(await stayed(tab), true);
});

on("two steps back at once mix no places up", "/a", async (tab) => {
  await tab.scroll(1200);
  await tab.click("/b");
  await tab.scroll(700);
  await tab.click("/c");
  await tab.scroll(300);
  await tab.run("history.back(); setTimeout(() => history.back(), 5); 0");
  await tab.shown("/a");
  await tab.place(1200);
  await tab.run("history.forward()");
  await tab.shown("/b");
  await tab.place(700);
});

on("a reload keeps the place, before and after a soft change", "/a", async (tab) => {
  await tab.scroll(900);
  await tab.reload();
  await tab.place(900);
  await tab.click("/b");
  await tab.scroll(700);
  await tab.reload();
  await tab.shown("/b");
  await tab.place(700);
  await tab.run("history.back()");
  await tab.shown("/a");
  await tab.place(900);
});

on("back from a page that was loaded for real", "/a", async (tab) => {
  // Without the page cache, which would hide a lost place.
  await tab.run('addEventListener("unload", () => {})');
  await tab.scroll(1200);
  await tab.click("/inline");
  await tab.run("history.back()");
  await tab.shown("/a");
  await tab.place(1200);
});

on("the page that still stands there does not jump while the next one loads", "/a", async (tab) => {
  const watch = (title) => tab.run(`window.jumped = false; addEventListener("scroll", () => { if (document.title === "${title}") window.jumped = true; }); 0`);
  await tab.scroll(1200);
  await tab.click("/b");
  await tab.scroll(700);
  await watch("/b");
  await tab.run("history.back()");
  await tab.shown("/a");
  assert.equal(await tab.run("window.jumped"), false, "back");
  await tab.run("history.forward()");
  await tab.shown("/b");
  await tab.reload();
  await tab.run("history.back()");
  await tab.shown("/a");
  await tab.place(1200);
  await watch("/a");
  await tab.run("history.forward()");
  await tab.shown("/b");
  assert.equal(await tab.run("window.jumped"), false, "forward to an entry that was reloaded");
});
