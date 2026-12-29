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

const links = [
  "/a",
  "/b",
  "/c",
  "/inline",
  "/module",
  "/shadow",
  "/data",
  "/theme",
  "/inline#part",
  "/importmap",
  "/mime-param",
  "/jscript",
  "/nomodule",
  "/ldjson",
  "/slow",
  "/b#%ZZ",
  "/persist-a",
  "/persist-b",
  "/persist-c",
  "/sub1/page",
  "/sub2/page",
]
  .map((to) => `<a href="${to}">${to}</a> `)
  .join("");
const page = (path, content = "", { head = "", tail = "", soft = true } = {}) => [
  path,
  `<!doctype html><html><head><title>${path}</title>${head}</head><body><main><h1>${path}</h1>${links}${content}</main>` +
    `<p style="height:3000px">long</p>${soft ? SOFT : ""}${tail}</body></html>`,
];
const STATE = '<p id="state">dead</p><p id="part">part</p>';
const PERSIST_BOOT = '<script data-nv-persist="shell">window.bootRuns=(window.bootRuns||0)+1</script>';
const PERSIST_ASIDE = (label) => `<aside data-nv-persist="shell" id="shell-aside">${label}</aside>`;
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
  page("/importmap", '<p id="imap">ok</p>', {
    head: '<script type="importmap">{"imports":{"nv":"/program.js"}}</script>',
  }),
  page("/mime-param", STATE, { tail: `<script type="text/javascript; charset=utf-8">${RUN}</script>` }),
  page("/jscript", STATE, { tail: `<script type="text/jscript">${RUN}</script>` }),
  page("/nomodule", '<p id="nm">ok</p>', { tail: '<script nomodule>window.ranNoModule=true</script>' }),
  page("/ldjson", '<script type="application/ld+json">{"@type":"WebPage"}</script>'),
  page("/slow", '<p id="slow-body">slow-ok</p>'),
  page("/persist-a", PERSIST_ASIDE("from-a"), { tail: PERSIST_BOOT }),
  // Intermediate reuse stub drops the body script; `ran` must remember `PERSIST_BOOT` ran!
  page("/persist-b", PERSIST_ASIDE("stub-b")),
  page("/persist-c", PERSIST_ASIDE("stub-c"), { tail: PERSIST_BOOT }),
  page("/sub1/page", STATE, { head: '<script data-nv-persist defer src="./app.js"></script>' }),
  page("/sub2/page", STATE, { head: '<script data-nv-persist defer src="./app.js"></script>' }),
]);

let lastPersistHeader = null;
let slowDelayMs = 140;
let server, base, chrome;
before(async () => {
  server = http.createServer((req, res) => {
    const { pathname } = new URL(req.url, "http://localhost");
    if (req.headers["x-nv-persist"] !== undefined) lastPersistHeader = req.headers["x-nv-persist"];
    else if (pathname.startsWith("/persist-")) lastPersistHeader = "";
    const send = () => {
      if (pathname === "/program.js") {
        res.writeHead(200, { "content-type": "text/javascript" });
        res.end(RUN);
        return;
      }
      if (pathname === "/sub1/app.js") {
        res.writeHead(200, { "content-type": "text/javascript" });
        res.end('document.getElementById("state").textContent="sub1"');
        return;
      }
      if (pathname === "/sub2/app.js") {
        res.writeHead(200, { "content-type": "text/javascript" });
        res.end('document.getElementById("state").textContent="sub2"');
        return;
      }
      const body = PAGES.get(pathname);
      res.writeHead(body ? 200 : 404, { "content-type": "text/html" });
      res.end(body);
    };
    if (pathname === "/slow" && slowDelayMs > 0) setTimeout(send, slowDelayMs);
    else send();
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

on("data-nv-persist script survives reuse stubs and never collides with same-key layout regions", "/persist-a", async (tab) => {
  assert.equal(await tab.run("window.bootRuns"), 1);
  await tab.run('document.getElementById("shell-aside").dataset.marker = "live"');
  await tab.click("/persist-b");
  assert.equal(await stayed(tab), true, "nav to reuse stub stays soft");
  assert.equal(await tab.run('document.getElementById("shell-aside").dataset.marker'), "live");
  assert.equal(await tab.run('document.getElementById("shell-aside").textContent'), "from-a");
  assert.equal(lastPersistHeader, "shell", "X-NV-Persist includes region key once without script collision");
  // Next nav carries the body `<script data-nv-persist="shell">` again; persistent `ran` set keeps it soft!
  await tab.click("/persist-c");
  assert.equal(await stayed(tab), true, "script omitted from stub body must still be remembered in ran set");
  assert.equal(await tab.run("window.bootRuns"), 1);
  assert.equal(await tab.run('document.getElementById("shell-aside").dataset.marker'), "live");
});

on("script type detection: importmap/MIME-param/jscript hard-load, ld+json/nomodule stay soft", "/a", async (tab) => {
  await tab.click("/ldjson");
  assert.equal(await stayed(tab), true, "application/ld+json stays soft");
  await tab.click("/nomodule");
  assert.equal(await stayed(tab), true, "nomodule script stays soft");
  assert.equal(await tab.run("window.ranNoModule || false"), false);

  for (const [to, check] of [
    ["/mime-param", 'location.pathname === "/mime-param"'],
    ["/jscript", 'document.getElementById("state").textContent === "alive"'],
    ["/importmap", 'Boolean(document.querySelector(\'script[type="importmap"]\'))'],
  ]) {
    await tab.click("/a");
    await tab.run("window.stayed = true");
    await tab.click(to);
    assert.equal(await stayed(tab), false, `${to} must force a real load`);
    assert.equal(await tab.run(check), true, `${to} script/importmap must be active`);
  }
});

on("relative script src resolves against finalUrl across subpaths", "/sub1/page", async (tab) => {
  assert.equal(await tab.run('document.getElementById("state").textContent'), "sub1");
  await tab.click("/sub2/page");
  assert.equal(await stayed(tab), false, "different subpath ./app.js must force real load");
  assert.equal(await tab.run('document.getElementById("state").textContent'), "sub2");
});

on("double-click mid-fetch ignores aborted cached promise and completes cleanly", "/a", async (tab) => {
  await tab.run(`
    const link = document.querySelector('a[href="/slow"]');
    link.click();
    setTimeout(() => link.click(), 25);
    0
  `);
  await tab.shown("/slow");
  assert.equal(await stayed(tab), true);
  assert.equal(await tab.run('document.getElementById("slow-body").textContent'), "slow-ok");
});

on("back-then-forward mid-fetch aborts stale back load and keeps forward page intact", "/slow", async (tab) => {
  await tab.click("/b");
  await tab.run("history.back(); setTimeout(() => history.forward(), 25); 0");
  await sleep(300);
  assert.equal(await stayed(tab), true);
  assert.equal(await tab.run("location.pathname"), "/b");
  assert.equal(await tab.run("document.title"), "/b");
});

on("malformed #%ZZ fragment swaps softly without throwing URIError", "/a", async (tab) => {
  await tab.click("/b#%ZZ", "/b");
  assert.equal(await stayed(tab), true);
  assert.equal(await tab.run("location.pathname + location.hash"), "/b#%ZZ");
});
