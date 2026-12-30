// Run with `node hosts/web-shell/tests/appearance.mjs` after building the dev bundle.
import assert from "node:assert/strict";
import { collectPageErrors, navigateAndWait, pollUntil, waitForEvent } from "../../../scripts/e2e/chrome_cdp.mjs";
import { connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome } from "../e2e/cdp.mjs";
import { WEB_SHELL_DIR, clickElement, pressKey, waitForCondition } from "../e2e/helpers.mjs";
import { capturePng, findByTestId, setViewport } from "../e2e/kitchen_sink/helpers.mjs";

const { server, port } = await startStaticServer(WEB_SHELL_DIR);
let chrome;
let cdp;

const read = (fn) => evalJs(cdp, `(${fn})()`);
const capture = (name) => capturePng(cdp, process.env.NV_KS_QA_DIR, name);

// Theme commits suppress transitions for a paint regardless of the motion preference.
const afterThemePaint = () => waitForCondition(cdp, "theme commit painted",
  () => !document.querySelector(".nv-no-transition"));

async function media(scheme, reduced = false, contrast = false, forced = false) {
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [
      { name: "prefers-color-scheme", value: scheme },
      { name: "prefers-reduced-motion", value: reduced ? "reduce" : "no-preference" },
      { name: "prefers-contrast", value: contrast ? "more" : "no-preference" },
      { name: "forced-colors", value: forced ? "active" : "none" },
    ],
  });
  // Let both the media listeners and the system-env microtask deliver their updates.
  await read(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)))));
  await afterThemePaint();
}

async function mount(app) {
  await navigateAndWait(cdp, `http://127.0.0.1:${port}/?bundle=dev&reset=1&ws=off&app=${app}`);
  await waitForCondition(cdp, "shell mounted", () => Boolean(window.__nvController));
  await afterThemePaint();
}

const topbar = () => read(() => getComputedStyle(document.querySelector(".topbar")).backgroundColor);
const setTheme = value => evalJs(cdp, `window.__nvController.set_prop("theme", ${JSON.stringify(value)})`);

async function checkReload() {
  await media("dark", true);
  await mount("kitchen-sink");
  const dark = await topbar();
  const surface = () => read(() => getComputedStyle(document.querySelector("[data-testid=kitchen-sink-root]")).backgroundColor);
  const darkSurface = await surface();
  for (const id of ["ks-workbench-toggle", "ks-theme-mode-light", "ks-workbench-toggle"]) {
    await clickElement(cdp, findByTestId(id), id);
  }
  const light = await topbar();
  const lightSurface = await surface();
  assert.notEqual(light, dark);
  assert.notEqual(lightSurface, darkSurface);
  assert.equal(await read(() => window.__nvController.save_snapshot_now()), true);
  await read(() => {
    const url = new URL(location.href);
    url.searchParams.delete("reset");
    history.replaceState(null, "", url);
  });
  const loaded = waitForEvent(cdp, "Page.loadEventFired");
  await cdp.send("Page.reload");
  await loaded.promise;
  await waitForCondition(cdp, "Kitchen Sink restored", () => window.__nvController?.restored_from_snapshot());
  assert.equal(await surface(), lightSurface, "Workbench Light must persist on a dark OS");
  assert.equal(await topbar(), light, "reloading overwrote the Workbench Light top bar");
  await capture("workbench-light-reloaded");
  assert.equal(await read(() => {
    const app = JSON.parse(window.__nvWasmMod.registered_web_apps()).find(a => a.slug === "kitchen-sink");
    return Number(document.getElementById("app").dataset.nvSchema) === app.schemaVersion;
  }), true, "the shell manifest must use the runtime snapshot schema");
}

async function checkStudio() {
  await media("light");
  await mount("studio&theme=light");
  const polarity = () => read(() => document.getElementById("app").innerText.match(/(Light|Dark) \|/g));
  const initial = await polarity();
  assert.ok(initial?.includes("Light |"));
  for (const os of ["dark", "light", "dark"]) {
    await media(os);
    assert.deepEqual(await polarity(), initial, `Studio lost its light pin on OS ${os}`);
  }
  await capture("studio-pinned");
  const light = await topbar();
  assert.equal(await setTheme("auto"), true);
  assert.ok((await polarity()).includes("Dark |"), "Studio did not release its URL pin");
  assert.notEqual(await topbar(), light);
  await media("light");
  assert.deepEqual(await polarity(), initial);
  assert.equal(await topbar(), light);
  assert.equal(await setTheme("dark"), true);
  assert.ok((await polarity()).includes("Dark |"));
  assert.equal(await setTheme("system"), true);
  assert.deepEqual(await polarity(), initial);
}

async function checkKitchenSink() {
  await media("dark");
  await mount("kitchen-sink");
  const colors = () => read(() => {
    const find = id => document.querySelector(`[data-testid="${id}"]`);
    const style = id => getComputedStyle(find(id));
    const samples = [
      "ks-type-oldstyle", "ks-type-zero", "ks-type-fractions", "ks-type-ordinal",
      "ks-type-smcp", "ks-type-c2sc", "ks-type-ss01", "ks-type-noliga",
      "ks-trunc-ellipsis", "ks-trunc-clip", "ks-trunc-token", "ks-trunc-mixed",
      "ks-clamp-ellipsis", "ks-clamp-clip", "ks-clamp-token",
    ];
    return {
      surface: style("kitchen-sink-root").backgroundColor,
      title: style("ks-brand-title").color,
      transitions: style("ks-workbench-toggle").transitionDuration.split(",").map(parseFloat),
      text: Object.fromEntries(samples.map(id => [id, [
        style(id).color, getComputedStyle(find(id).previousElementSibling).color,
      ]])),
    };
  });
  const darkBar = await topbar();
  const dark = await colors();
  await media("light");
  const light = await colors();
  const lightBar = await topbar();
  assert.notEqual(lightBar, darkBar, "the top bar must follow a live OS change");
  assert.notEqual(light.surface, dark.surface);
  for (const [id, pair] of Object.entries(light.text)) {
    assert.notEqual(pair[0], dark.text[id][0], id);
    assert.notEqual(pair[1], dark.text[id][1], `${id} caption`);
  }
  await read(() => document.querySelector("[data-testid=ks-type-oldstyle]").scrollIntoView({ block: "center" }));
  await capture("samples-light");
  await media("light", true, true);
  const contrast = await colors();
  assert.notEqual(contrast.title, light.title);
  assert.ok(light.transitions.some(seconds => seconds > 0), "normal motion needs a color transition");
  assert.ok(contrast.transitions.every(seconds => seconds === 0), "reduced motion must disable transitions");
  for (const [id, pair] of Object.entries(contrast.text)) assert.notEqual(pair[0], light.text[id][0], id);
  await capture("samples-contrast");
  await media("dark");
  assert.deepEqual(await colors(), dark, "return to dark");
  assert.equal(await topbar(), darkBar);
  await mount("kitchen-sink&theme=light");
  assert.equal(await topbar(), lightBar);
  assert.equal(await setTheme("system"), true);
  assert.equal(await topbar(), darkBar);
  assert.equal((await colors()).surface, dark.surface);
  await media("light");
  assert.equal(await topbar(), lightBar);
  await media("dark");
  assert.equal(await topbar(), darkBar);
  for (const [pin, os, pinned, system, pinBar, osBar] of [
    ["light", "dark", light, dark, lightBar, darkBar],
    ["dark", "light", dark, light, darkBar, lightBar],
  ]) {
    await media(pin, true);
    await mount(`kitchen-sink&theme=${pin}`);
    await media(os, true);
    assert.equal((await colors()).surface, pinned.surface, `Workbench lost its ${pin} launch preference`);
    assert.equal(await topbar(), pinBar);
    for (const id of ["ks-workbench-toggle", "ks-theme-mode-system"]) {
      await clickElement(cdp, findByTestId(id), id);
    }
    await afterThemePaint();
    assert.equal((await colors()).surface, system.surface, `System must release ?theme=${pin} immediately`);
    assert.equal(await topbar(), osBar);
    await media(pin, true);
    assert.equal((await colors()).surface, pinned.surface);
    await media(os, true);
    assert.equal(await topbar(), osBar);
    await clickElement(cdp, findByTestId("ks-workbench-toggle"), "Close Workbench");
  }
  console.log("Kitchen Sink", [dark, light, contrast].map(({ surface, title, transitions, text }) =>
    ({ surface, title, transitions, oldstyle: text["ks-type-oldstyle"] })));
}

async function checkShell() {
  // Compare the same resting state before and after the pointer leaves Workbench.
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 0, y: 0, button: "none" });
  await media("light", true);
  // The dark DevTools panel sits beside the app. It must not recolor the page around it.
  const page = () => read(() => {
    const paint = (selector) => {
      const { color, backgroundColor } = getComputedStyle(document.querySelector(selector));
      return [color, backgroundColor];
    };
    return {
      scheme: getComputedStyle(document.documentElement).colorScheme,
      topbar: paint(".topbar"),
      search: paint("#app [data-testid=ks-search-input]"),
      button: paint("#app [data-testid=ks-workbench-toggle]"),
    };
  });
  const pageBefore = await page();
  for (const id of ["nv-tv-toggle", "nv-devtools-toggle"]) {
    const selector = `document.getElementById("${id}")`;
    const background = () => evalJs(cdp, `getComputedStyle(${selector}).backgroundColor`);
    const before = await background();
    await clickElement(cdp, selector, id);
    const after = await background();
    assert.notEqual(after, before, id);
    assert.equal(await evalJs(cdp, `${selector}.getAttribute('aria-pressed')`), "true");
    console.log(id, before, after);
    await capture(id);
    assert.deepEqual(await page(), pageBefore, `${id} recolored the page`);
    await clickElement(cdp, selector, id);
    assert.equal(await evalJs(cdp, `${selector}.getAttribute('aria-pressed')`), "false");
    assert.deepEqual(await page(), pageBefore, `${id} left the page recolored`);
  }
  await media("light", true, false, true);
  const active = await read(() => {
    const links = document.querySelectorAll('#nv-app-switcher [aria-current="page"]');
    const style = getComputedStyle(links[0]);
    return { count: links.length, id: links[0].id, color: style.color, fill: style.backgroundColor, border: style.borderStyle };
  });
  assert.equal(active.count, 1);
  assert.equal(active.id, "tab-kitchen-sink");
  assert.equal(active.border, "solid");
  assert.notEqual(active.fill, active.color);
  const sidebar = await read(() => {
    const rows = [...document.querySelectorAll('#app [data-testid^="ks-nav-"][role=button]')];
    const current = rows.filter(el => el.getAttribute("aria-current") === "page");
    const style = getComputedStyle(current[0]);
    const other = getComputedStyle(rows.find(el => el !== current[0]));
    return {
      count: current.length, id: current[0].dataset.testid, border: style.borderTopStyle,
      width: parseFloat(style.borderTopWidth), otherWidth: parseFloat(other.borderTopWidth),
      color: style.borderTopColor, background: style.backgroundColor,
    };
  });
  assert.equal(sidebar.count, 1);
  assert.equal(sidebar.id, "ks-nav-overview");
  assert.equal(sidebar.border, "solid");
  assert.ok(sidebar.width > sidebar.otherWidth);
  assert.notEqual(sidebar.color, sidebar.background);
  console.log("Forced colors", active, sidebar);
  await capture("forced");
  await media("light", true);
  await read(() => document.querySelector("#tab-studio").focus());
  await pressKey(cdp, { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  const outline = await read(() => getComputedStyle(document.activeElement).outline);
  assert.match(outline, /2px solid/);
  console.log("Keyboard focus", outline);
  await capture("focus");
}

async function checkLargeText() {
  const searchSize = () => read(() =>
    parseFloat(getComputedStyle(document.querySelector("[data-testid=ks-search-input]")).fontSize));
  const normalSize = await searchSize();
  for (const id of ["ks-workbench-toggle", "ks-text-scale-200", "ks-workbench-toggle"]) {
    await clickElement(cdp, findByTestId(id), id);
  }
  await pollUntil("200% text", async () => await searchSize() >= 2 * normalSize);
  for (const width of [320, 640, 1024]) {
    await setViewport(cdp, width, 844, width === 320);
    const geometry = await read(() => {
      const byId = id => document.querySelector(`[data-testid="${id}"]`);
      const search = byId("ks-search-input");
      const title = byId("ks-brand-title");
      const mark = title.previousElementSibling;
      const style = getComputedStyle(search);
      const inset = [style.paddingTop, style.paddingBottom, style.borderTopWidth, style.borderBottomWidth]
        .reduce((sum, value) => sum + parseFloat(value), 0);
      return {
        gap: search.getBoundingClientRect().left - title.getBoundingClientRect().right,
        searchInner: search.getBoundingClientRect().height - inset,
        line: parseFloat(style.lineHeight),
        logo: mark.getBoundingClientRect().height,
        logoText: mark.firstElementChild.getBoundingClientRect().height,
        minWidth: getComputedStyle(byId("ks-toolbar").lastElementChild).minWidth,
        overflow: style.textOverflow,
        crumbs: Array.from(byId("ks-topbar-breadcrumb").children, el => getComputedStyle(el).textOverflow),
      };
    });
    console.log(width, geometry);
    await capture(`toolbar-${width}`);
    assert.ok(geometry.gap > 0 && geometry.searchInner + 1 >= geometry.line);
    assert.ok(geometry.logo > geometry.logoText);
    assert.equal(geometry.overflow, "ellipsis", "a filter hint that does not fit ends in an ellipsis");
    if (width >= 640) {
      assert.notEqual(geometry.minWidth, "40%");
      assert.equal(geometry.crumbs.filter(value => value === "ellipsis").length, 2);
    }
  }
}

async function checkDock() {
  await setViewport(cdp, 320, 844, true);
  const toggle = () => clickElement(cdp, 'document.getElementById("nv-devtools-toggle")', "DevTools");
  await toggle();
  for (const [width, height] of [[320, 844], [640, 320], [1024, 768], [320, 568]]) {
    await setViewport(cdp, width, height, width <= 640);
    const { app, dock, viewport } = await read(() => {
      const rect = id => document.getElementById(id).getBoundingClientRect().toJSON();
      return { app: rect("app"), dock: rect("nv-devtools-dock"), viewport: innerWidth };
    });
    assert.equal(viewport, width);
    for (const rect of [app, dock]) {
      assert.ok(rect.width > 0 && rect.height > 0, JSON.stringify(rect));
      assert.ok(rect.left >= 0 && rect.right <= width && rect.bottom <= height, JSON.stringify(rect));
    }
    if (width <= 640) {
      assert.ok(dock.top >= app.bottom && app.width === width && dock.width === width);
    } else {
      assert.ok(dock.left >= app.right, "resizing back to desktop must restore the side dock");
    }
    if (height === 844) await capture("devtools-bottom");
  }
  await toggle();
  await setViewport(cdp, 1280, 840, false);
}

async function checkZoom() {
  await setViewport(cdp, 320, 844, true);
  const bounds = await read(() => {
    const nav = document.querySelector(".app-switcher");
    for (let i = 0; i < 3; i++) {
      const link = nav.firstElementChild.cloneNode(true);
      link.id = `demo-${i}`;
      link.textContent = `Demo ${i}`;
      nav.append(link);
    }
    document.querySelector(".topbar").style.zoom = "2";
    const start = nav.scrollLeft;
    nav.lastElementChild.focus();
    return {
      right: nav.getBoundingClientRect().right, width: window.innerWidth,
      dot: getComputedStyle(document.querySelector(".brand-dot")).flexShrink,
      scrollbar: getComputedStyle(nav).scrollbarWidth,
      reachable: nav.scrollWidth === nav.clientWidth || nav.scrollLeft > start,
    };
  });
  console.log("Zoomed switcher", bounds);
  assert.ok(bounds.right <= bounds.width && bounds.reachable);
  assert.equal(bounds.dot, "0");
  assert.equal(bounds.scrollbar, "none", "no scrollbar across the switcher");
  await capture("zoom");
}

try {
  chrome = await launchHeadlessChrome(findChromeBinary());
  cdp = await connectFirstPage(chrome);
  const errors = collectPageErrors(cdp);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await setViewport(cdp, 1280, 840, false);
  await checkReload();
  await checkStudio();
  await checkKitchenSink();
  await checkShell();
  await checkDock();
  await checkLargeText();
  await checkZoom();
  assert.deepEqual([...errors.consoleErrors, ...errors.pageErrors], []);
} finally {
  cdp?.close();
  if (chrome) await stopChrome(chrome);
  server.close();
}
