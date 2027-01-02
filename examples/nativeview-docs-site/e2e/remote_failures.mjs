// What a reader sees when a page or the search index does not arrive (imported by run.mjs):
//  1. Without a network, the page says so; "Try again" keeps the button in place and loads the page.
//  2. A returning network loads the page without the reader.
//  3. A file of an older deployment (404) asks for a reload, and the link does reload the page.
//  4. Search says the same, and finds something after the next attempt.

const PAGE = `/docs/guides/styling/`;
const LINK = `[data-testid="docs-sidebar-desktop"] a[href$="/docs/guides/styling"], [data-testid="docs-sidebar-desktop"] a[href$="/docs/guides/styling/"]`;
const byId = (id) => `document.querySelector('[data-testid="${id}"]')`;
// The page before stays in the document, hidden: any visible match counts, not the first match.
const shown = (id) => `[...document.querySelectorAll('[data-testid="${id}"]')].some((e) => e.checkVisibility())`;

/** Lets the files that match `urlPattern` fail as `answer.status` says, until it is null. */
async function intercept(cdp, urlPattern) {
  const answer = { status: "offline", asked: 0 };
  cdp.on("Fetch.requestPaused", ({ requestId }) => {
    answer.asked += 1;
    if (answer.status === null) return cdp.send("Fetch.continueRequest", { requestId });
    if (answer.status === "offline") {
      return cdp.send("Fetch.failRequest", { requestId, errorReason: "InternetDisconnected" });
    }
    return cdp.send("Fetch.fulfillRequest", { requestId, responseCode: answer.status });
  });
  await cdp.send("Fetch.enable", { patterns: [{ urlPattern }] });
  return answer;
}

export async function runRemoteFailureScenarios({ createPageCdp, debugPort, origin, shotsDir, path, assert }) {
  console.log("==> Remote failures: a page and the search index that do not arrive");

  async function open() {
    const { cdp } = await createPageCdp(debugPort);
    await cdp.setViewport(1440, 900, false, 1);
    await cdp.navigate(`${origin}/docs/`);
    await cdp.eval(`if (typeof window.__NV_HYDRATE_DOCS__ === "function") void window.__NV_HYDRATE_DOCS__()`);
    await cdp.waitFor(`!!window.__NV_DOCS__`, 15000, "hydration");
    return cdp;
  }
  async function goToPage(cdp) {
    await cdp.eval(`document.querySelector('${LINK.replaceAll("'", "\\'")}').click()`);
    await cdp.waitFor(`location.pathname.includes("${PAGE.slice(0, -1)}")`, 5000, "route change");
  }
  const text = (cdp, id) => cdp.eval(`${byId(id)}.innerText`);

  // 1. No network, then again by hand.
  {
    const cdp = await open();
    const answer = await intercept(cdp, "*.nv-page*");
    await goToPage(cdp);
    await cdp.waitFor(shown("docs-page-failed"), 8000, "failure shown");
    assert((await text(cdp, "docs-page-failed")).includes("Check your connection"), "the reader is told what to do");
    assert(!(await cdp.eval(shown("docs-page-loading"))), "nothing says that the page is loading");
    await cdp.capturePng(path.join(shotsDir, "page-failed.png"));
    assert(answer.asked === 1, `a failure is not repeated by itself: ${answer.asked} requests`);

    await cdp.eval(`window.__button = ${byId("docs-page-failed-retry")}; window.__button.focus(); window.__button.click()`);
    await cdp.waitFor(`true`, 200, "task");
    for (let i = 0; i < 100 && answer.asked < 2; i++) await new Promise((r) => setTimeout(r, 20));
    assert(answer.asked === 2, `"Try again" asks the server once: ${answer.asked}`);
    await cdp.waitFor(shown("docs-page-failed"), 8000, "second failure shown");
    assert(
      await cdp.eval(`window.__button === ${byId("docs-page-failed-retry")} && document.activeElement === window.__button`),
      "the focus stays on the button",
    );

    answer.status = null;
    await cdp.eval(`window.__button.click()`);
    await cdp.waitFor(`${shown("docs-article")} && !(${shown("docs-page-failed")})`, 8000, "page after the next attempt");
    await cdp.capturePng(path.join(shotsDir, "page-after-retry.png"));
  }

  // 2. The network returns.
  {
    const cdp = await open();
    const answer = await intercept(cdp, "*.nv-page*");
    await goToPage(cdp);
    await cdp.waitFor(shown("docs-page-failed"), 8000, "failure shown");
    answer.status = null;
    await cdp.eval(`window.dispatchEvent(new Event("online"))`);
    await cdp.waitFor(`${shown("docs-article")} && !(${shown("docs-page-failed")})`, 8000, "page after the network returned");
  }

  // 3. The site was deployed again.
  {
    const cdp = await open();
    const answer = await intercept(cdp, "*.nv-page*");
    answer.status = 404;
    await goToPage(cdp);
    await cdp.waitFor(shown("docs-page-failed-reload"), 8000, "reload link");
    await cdp.capturePng(path.join(shotsDir, "page-outdated.png"));
    answer.status = null;
    await cdp.eval(`window.__before = true; ${byId("docs-page-failed-reload")}.click()`);
    await cdp.waitFor(`window.__before !== true && ${shown("docs-article")}`, 15000, "page after the reload");
  }

  // 4. Search.
  {
    const cdp = await open();
    const answer = await intercept(cdp, "*search.nv-idx*");
    await cdp.eval(`${byId("docs-search-trigger")}.click()`);
    await cdp.waitFor(shown("docs-search-failed"), 8000, "search failure shown");
    await cdp.capturePng(path.join(shotsDir, "search-failed.png"));
    assert(!(await cdp.eval(shown("docs-search-empty"))), "nobody has searched yet");
    const lefts = await cdp.eval(
      `[...document.querySelectorAll('[data-testid^="docs-search-hit-"]')].map((row) => row.children[1].getBoundingClientRect().left)`,
    );
    assert(lefts.length > 1 && lefts.every((x) => x === lefts[0]), `titles of the hits start at one line: ${lefts}`);
    answer.status = null;
    await cdp.eval(`${byId("docs-search-failed-retry")}.click()`);
    await cdp.waitFor(`!(${shown("docs-search-failed")})`, 8000, "search after the next attempt");
    await cdp.eval(`document.querySelector('[data-testid="docs-search-input"]').focus()`);
    await cdp.send("Input.insertText", { text: "styling" });
    await cdp.waitFor(shown("docs-search-hit-0"), 8000, "a hit");
  }
}
