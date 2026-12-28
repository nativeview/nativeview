// Run with node --test. The page uses the actual replay and hydration scripts.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, stopChrome,
} from "../../../../hosts/web-shell/e2e/cdp.mjs";

const source = path => readFileSync(new URL(path, import.meta.url), "utf8");
const replay = source("../../../backends/web/js/replay_page.js").replace("export default ", "");
const boot = source("../src/hydrate.js");

for (const strategy of ["intent", "paint"]) {
  test(strategy + " boots once and dispatches early link presses only on drain", async () => {
    const chrome = await launchHeadlessChrome(findChromeBinary());
    try {
      const cdp = await connectFirstPage(chrome);
      const html = `<!doctype html><div id="app">
        <a href="/detail" data-nv-press data-nv-id="7"><span>Open</span></a>
        <a href="/other" data-nv-press data-nv-id="8">Other</a>
        <div data-nv-id="99"><a href="/external-page">Plain link</a></div>
        </div><script data-nv-early-link-taps>(${replay.trim().replace(/;$/, "")})("app","Escape")</script>
        <script data-nv-boot-strategy="${strategy}" data-src="/boot.js">${boot}</script>
        <script>
          window.before = document.querySelectorAll("script[src]").length;
          document.links[0].dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true}));
          document.links[0].click();
          document.links[1].click();
          window.navigations = [];
          window.fetch = url => {
            window.navigations.push(new URL(url).pathname);
            return new Promise(() => {});
          };
          document.links[2].click();
          document.dispatchEvent(new Event("touchstart"));
          document.dispatchEvent(new Event("pointerdown"));
        </script>`;
      const errors = [];
      cdp.on("Runtime.exceptionThrown", e => errors.push(e.exceptionDetails.text));
      await cdp.send("Runtime.enable");
      await cdp.send("Page.enable");
      await cdp.send("Fetch.enable", { patterns: [{urlPattern: "*"}] });
      cdp.on("Fetch.requestPaused", e => {
        const js = e.request.url.endsWith("/boot.js");
        const body = js ? "window.ready = true" : html;
        void cdp.send("Fetch.fulfillRequest", {
          requestId: e.requestId, responseCode: 200,
          responseHeaders: [{name:"Content-Type", value:js ? "text/javascript" : "text/html"}],
          body: Buffer.from(body).toString("base64"),
        });
      });
      const loaded = new Promise(resolve => cdp.on("Page.loadEventFired", resolve));
      await cdp.send("Page.navigate", {url: "https://workspace.test/"});
      await loaded;
      const result = await evalJs(cdp, `(async () => {
        for (let frame = 0; frame < 60 && !window.ready; frame++)
          await new Promise(requestAnimationFrame);
        const drain = document.__nvHost.replay.app;
        return [window.before, window.ready, document.querySelectorAll("script[src]").length,
          location.pathname, window.navigations, drain().map(event => [event.k, event.id]), drain()];
      })()`);
      assert.deepEqual(errors, []);
      assert.deepEqual(result, [0, true, 1, "/", ["/external-page"], [["p",7],["p",8]], []]);
      cdp.close();
    } finally {
      await stopChrome(chrome);
    }
  });
}
